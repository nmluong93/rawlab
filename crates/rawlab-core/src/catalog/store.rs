//! [`Catalog`]: the SQLite file and every read and write of it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::recipe::{EditRecipe, RecipeError};

use super::marks::{ColorLabel, Flag};
use super::schema::{check_version, migrate};

/// Why a catalog operation failed.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("catalog database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("could not create the catalog folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("this catalog was made by a newer version of rawlab (schema {0}); update rawlab to open it")]
    NewerVersion(u32),
    #[error("file paths that are not valid UTF-8 cannot be stored yet: {0}")]
    NonUtf8Path(String),
    #[error("thumbnail: {0}")]
    Thumbnail(String),
    #[error("the saved edits cannot be read: {0}")]
    Recipe(#[from] RecipeError),
    #[error("photo {0} is not in the catalog")]
    NotFound(i64),
    #[error("{0} already holds a rawlab library; open it instead")]
    LibraryExists(String),
    #[error("{0} is not a rawlab library (it has no rawlab-catalog.db)")]
    NotALibrary(String),
}

/// A photo's row id in the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhotoId(pub i64);

/// One photo as the library lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogPhoto {
    pub id: PhotoId,
    /// Absolute path of the original. A photo inside the library folder is stored relative to
    /// it, so this follows the library to wherever its drive is mounted.
    pub path: PathBuf,
    pub file_name: String,
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// Capture time as the camera wrote it (`YYYY:MM:DD HH:MM:SS`).
    pub captured: Option<String>,
    /// True when the photo has edits saved (a recipe other than the default).
    pub edited: bool,
    pub has_thumbnail: bool,
    /// Star rating, 0 (none) to [`super::MAX_RATING`].
    pub rating: u8,
    pub flag: Flag,
    pub label: ColorLabel,
    /// The photo's keywords, sorted ignoring case.
    pub keywords: Vec<String>,
}

/// What import knows about a photo it adds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewPhoto {
    /// Absolute path of the original; [`super::import_files`] passes it canonicalized, so the
    /// same file is never added twice under two spellings.
    pub path: PathBuf,
    pub file_size: u64,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub captured: Option<String>,
}

/// An open catalog. Each thread opens its own (SQLite connections are not shared); the file is
/// in WAL mode, so a background import and the UI can use it at the same time.
pub struct Catalog {
    pub(super) conn: Connection,
    /// The folder holding the catalog file (the library folder); `None` in memory.
    pub(super) root: Option<PathBuf>,
}

const PHOTO_COLUMNS: &str = "p.id, p.path, p.file_name, p.camera, p.lens, p.captured_at, \
     p.recipe IS NOT NULL, EXISTS (SELECT 1 FROM thumbnails t WHERE t.photo_id = p.id), \
     p.rating, p.flag, p.label, \
     (SELECT group_concat(k.name, char(31)) FROM photo_keywords pk \
      JOIN keywords k ON k.id = pk.keyword_id WHERE pk.photo_id = p.id)";

/// Switch the catalog to WAL, which lets readers and one writer work at once (the UI reads
/// while an import writes). The switch needs the file to itself, and SQLite reports a clash
/// with another connection opening it at that moment as busy without waiting, so retry
/// briefly; once any connection has switched, the mode is stored in the file.
fn enable_wal(conn: &Connection) -> Result<(), CatalogError> {
    const ATTEMPTS: u64 = 50;
    let mut attempt = 1;
    loop {
        match conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(())) {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::DatabaseBusy && attempt < ATTEMPTS =>
            {
                std::thread::sleep(Duration::from_millis(10 * attempt.min(10)));
                attempt += 1;
            }
            result => return Ok(result?),
        }
    }
}

impl Catalog {
    /// Open the catalog at `path`, creating it (and its folder) when it does not exist yet, and
    /// upgrading an older one.
    pub fn open(path: &Path) -> Result<Self, CatalogError> {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
        if let Some(dir) = dir {
            std::fs::create_dir_all(dir)?;
        }
        let root = match dir {
            Some(dir) => dir.canonicalize()?,
            None => std::env::current_dir()?,
        };
        let conn = Connection::open(path)?;
        // First, so the pragmas below wait for a busy catalog instead of failing at once.
        conn.busy_timeout(Duration::from_secs(5))?;
        check_version(&conn)?;
        enable_wal(&conn)?;
        // In WAL mode this is still safe against corruption, and commits skip an fsync each.
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        let mut catalog = Self::setup(conn, Some(root))?;
        catalog.make_paths_relative()?;
        Ok(catalog)
    }

    /// The library ID stored in the catalog file at `path`, read without changing the file
    /// (no upgrade, no WAL switch). `None` when it is not a catalog or predates library IDs.
    pub fn read_library_id(path: &Path) -> Option<String> {
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        conn.query_row("SELECT id FROM library", [], |r| r.get(0)).ok()
    }

    /// This library's ID, the same wherever its folder is mounted.
    pub fn library_id(&self) -> Result<String, CatalogError> {
        Ok(self.conn.query_row("SELECT id FROM library", [], |r| r.get(0))?)
    }

    /// Move everything in SQLite's write-ahead log into the catalog file and empty the log, so
    /// the library folder is complete on its own before its drive is unplugged.
    pub fn checkpoint(&self) -> Result<(), CatalogError> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// The library folder (the catalog file's folder); `None` for an in-memory catalog.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    fn photo_from_row(&self, r: &rusqlite::Row<'_>) -> rusqlite::Result<CatalogPhoto> {
        let mut photo = photo_from_row(r)?;
        let stored = photo.path.to_string_lossy().into_owned();
        photo.path = self.resolved_path(&stored);
        Ok(photo)
    }

    /// How long a statement waits for another connection's write to finish before it fails
    /// as busy (5 s from [`Catalog::open`]). The UI shortens it so a save never stalls a frame
    /// for long while an import writes; its autosave retries later instead.
    pub fn set_busy_timeout(&self, wait: Duration) -> Result<(), CatalogError> {
        Ok(self.conn.busy_timeout(wait)?)
    }

    /// A catalog that lives in memory only (tests).
    pub fn open_in_memory() -> Result<Self, CatalogError> {
        Self::setup(Connection::open_in_memory()?, None)
    }

    fn setup(mut conn: Connection, root: Option<PathBuf>) -> Result<Self, CatalogError> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        migrate(&mut conn)?;
        Ok(Self { conn, root })
    }

    /// Every photo, oldest capture first (photos without a capture time last), then by name.
    pub fn photos(&self) -> Result<Vec<CatalogPhoto>, CatalogError> {
        let sql = format!(
            "SELECT {PHOTO_COLUMNS} FROM photos p \
             ORDER BY p.captured_at IS NULL, p.captured_at, p.file_name, p.id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| self.photo_from_row(r))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// One photo.
    pub fn photo(&self, id: PhotoId) -> Result<CatalogPhoto, CatalogError> {
        let sql = format!("SELECT {PHOTO_COLUMNS} FROM photos p WHERE p.id = ?1");
        self.conn
            .query_row(&sql, [id.0], |r| self.photo_from_row(r))
            .optional()?
            .ok_or(CatalogError::NotFound(id.0))
    }

    /// The photo whose original is at `path` (absolute, spelled as import canonicalizes it),
    /// if it is in the catalog.
    pub fn find(&self, path: &Path) -> Result<Option<PhotoId>, CatalogError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM photos WHERE path = ?1",
                [self.stored_path(path)?],
                |r| r.get(0).map(PhotoId),
            )
            .optional()?)
    }

    /// Whether the catalog has a photo with this file name, size and capture time: the same
    /// shot copied in before, wherever it is now and under whatever name its copy got. A card
    /// imported again skips these.
    pub fn has_same_photo(
        &self,
        file_name: &str,
        file_size: u64,
        captured: Option<&str>,
    ) -> Result<bool, CatalogError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM photos WHERE file_size = ?2 AND captured_at IS ?3 \
             AND COALESCE(source_name, file_name) = ?1)",
            params![file_name, file_size as i64, captured],
            |r| r.get(0),
        )?)
    }

    /// Add a photo with its thumbnail (JPEG bytes). A photo whose path is already in the
    /// catalog is left as it is. Returns its id and whether it was added now.
    pub fn add(
        &mut self,
        photo: &NewPhoto,
        thumbnail: Option<&[u8]>,
    ) -> Result<(PhotoId, bool), CatalogError> {
        self.add_from(photo, thumbnail, None)
    }

    /// [`Self::add`] for a photo copied in from a card, where it was named `source_name`.
    pub fn add_copy(
        &mut self,
        photo: &NewPhoto,
        thumbnail: Option<&[u8]>,
        source_name: &str,
    ) -> Result<(PhotoId, bool), CatalogError> {
        self.add_from(photo, thumbnail, Some(source_name))
    }

    fn add_from(
        &mut self,
        photo: &NewPhoto,
        thumbnail: Option<&[u8]>,
        source_name: Option<&str>,
    ) -> Result<(PhotoId, bool), CatalogError> {
        let path = self.stored_path(&photo.path)?;
        let file_name = photo
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        let tx = self.conn.savepoint()?;
        let added = tx.execute(
            "INSERT INTO photos (path, file_name, file_size, camera, lens, captured_at, imported_at,
                 source_name)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ON CONFLICT (path) DO NOTHING",
            params![
                path,
                file_name,
                photo.file_size as i64,
                photo.camera,
                photo.lens,
                photo.captured,
                unix_now(),
                source_name
            ],
        )? == 1;
        let id = PhotoId(tx.query_row("SELECT id FROM photos WHERE path = ?1", [&path], |r| r.get(0))?);
        if added && let Some(jpeg) = thumbnail {
            tx.execute(
                "INSERT INTO thumbnails (photo_id, jpeg) VALUES (?1, ?2)",
                params![id.0, jpeg],
            )?;
        }
        tx.commit()?;
        Ok((id, added))
    }

    /// The photo's saved edits; the default recipe when it was never edited. A recipe saved by
    /// a newer build is an error, so it is never rendered (or saved over) with the wrong math.
    pub fn recipe(&self, id: PhotoId) -> Result<EditRecipe, CatalogError> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT recipe FROM photos WHERE id = ?1", [id.0], |r| r.get(0))
            .optional()?
            .ok_or(CatalogError::NotFound(id.0))?;
        match json {
            Some(j) => Ok(EditRecipe::from_json(&j)?),
            None => Ok(EditRecipe::default()),
        }
    }

    /// Save the photo's edits. The default recipe is stored as "not edited".
    pub fn save_recipe(&self, id: PhotoId, recipe: &EditRecipe) -> Result<(), CatalogError> {
        let json = (*recipe != EditRecipe::default()).then(|| recipe.to_json());
        let n = self.conn.execute(
            "UPDATE photos SET recipe = ?1, edited_at = ?2 WHERE id = ?3",
            params![json, unix_now(), id.0],
        )?;
        if n == 0 {
            return Err(CatalogError::NotFound(id.0));
        }
        Ok(())
    }

    /// Save the photo's edits only if `current()` still holds once this connection has the
    /// catalog's write lock; returns whether they were written. A background save checks
    /// that no newer save of the same photo was started, so it cannot overwrite newer edits.
    pub fn save_recipe_if(
        &self,
        id: PhotoId,
        recipe: &EditRecipe,
        current: impl FnOnce() -> bool,
    ) -> Result<bool, CatalogError> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if !current() {
            return Ok(false);
        }
        self.save_recipe(id, recipe)?;
        tx.commit()?;
        Ok(true)
    }

    /// The stored thumbnail (JPEG bytes), if there is one.
    pub fn thumbnail(&self, id: PhotoId) -> Result<Option<Vec<u8>>, CatalogError> {
        Ok(self
            .conn
            .query_row("SELECT jpeg FROM thumbnails WHERE photo_id = ?1", [id.0], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Replace the photo's thumbnail (JPEG bytes).
    pub fn set_thumbnail(&self, id: PhotoId, jpeg: &[u8]) -> Result<(), CatalogError> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO thumbnails (photo_id, jpeg) VALUES (?1, ?2)",
                params![id.0, jpeg],
            )
            .map_err(|e| match e {
                // The photo row is gone (removed meanwhile): the foreign key refuses the insert.
                rusqlite::Error::SqliteFailure(f, _)
                    if f.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    CatalogError::NotFound(id.0)
                }
                other => other.into(),
            })?;
        Ok(())
    }

    /// Remove a photo from the catalog, with its edits and thumbnail. The original file is
    /// not touched.
    pub fn remove(&self, id: PhotoId) -> Result<(), CatalogError> {
        self.conn.execute("DELETE FROM photos WHERE id = ?1", [id.0])?;
        Ok(())
    }
}

fn photo_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CatalogPhoto> {
    Ok(CatalogPhoto {
        id: PhotoId(r.get(0)?),
        path: PathBuf::from(r.get::<_, String>(1)?),
        file_name: r.get(2)?,
        camera: r.get(3)?,
        lens: r.get(4)?,
        captured: r.get(5)?,
        edited: r.get(6)?,
        has_thumbnail: r.get(7)?,
        rating: r.get::<_, i64>(8)?.clamp(0, super::MAX_RATING as i64) as u8,
        flag: Flag::from_db(r.get(9)?),
        label: ColorLabel::from_db(r.get(10)?),
        keywords: super::keywords::split_keywords(r.get::<_, Option<String>>(11)?),
    })
}

pub(super) fn path_text(path: &Path) -> Result<&str, CatalogError> {
    path.to_str()
        .ok_or_else(|| CatalogError::NonUtf8Path(path.display().to_string()))
}

pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
