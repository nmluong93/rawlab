//! Reading a Lightroom Classic catalog (`.lrcat`): every photo's file, star rating, flag,
//! color label and Develop settings.
//!
//! The catalog is never opened in place. It is copied (with its `-wal` file, if Lightroom left
//! one) into a scratch folder, the copy is read, and the copy is deleted, so the original is
//! only read and Lightroom's own lock is never touched.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use super::error::LightroomError;
use super::lua::{self, Lua};
use super::settings::LrSettings;
use crate::catalog::{ColorLabel, Flag, MAX_RATING};

/// One photo of a Lightroom catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct LrPhoto {
    /// The original's path as Lightroom last knew it (on the computer that wrote the catalog).
    pub path: PathBuf,
    /// The original's path relative to the catalog's folder, when Lightroom recorded one: used
    /// when the catalog and photos moved together to another drive or computer.
    pub relative: Option<PathBuf>,
    pub rating: u8,
    pub flag: Flag,
    pub label: ColorLabel,
    /// The Develop settings; `None` when the photo was never edited or they could not be read.
    pub settings: Option<LrSettings>,
    /// A virtual copy: a second set of edits for the same file.
    pub virtual_copy: bool,
    /// The photo's keywords (the keyword itself, not its parents in Lightroom's hierarchy).
    pub keywords: Vec<String>,
}

impl LrPhoto {
    /// Where the original is now: the recorded path, else the path relative to the catalog
    /// folder `catalog_dir`. `None` when neither exists.
    pub fn locate(&self, catalog_dir: &Path) -> Option<PathBuf> {
        // A relative path would resolve against the working directory (`/` from Finder).
        if self.path.is_absolute() && self.path.is_file() {
            return Some(self.path.clone());
        }
        let moved = catalog_dir.join(self.relative.as_ref()?);
        moved.is_file().then_some(moved)
    }
}

/// What a catalog holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LrCatalog {
    pub photos: Vec<LrPhoto>,
    /// Photos whose Develop settings could not be read (they import without edits).
    pub unreadable_settings: usize,
}

/// Read the Lightroom catalog at `lrcat`, through a copy in `scratch` (a folder this call may
/// create; the copy is removed afterwards). The catalog itself is only read.
pub fn read_catalog(lrcat: &Path, scratch: &Path) -> Result<LrCatalog, LightroomError> {
    let is_lrcat = lrcat
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lrcat"));
    if !is_lrcat {
        return Err(LightroomError::NotCatalog);
    }
    // Lightroom keeps this file while the catalog is open and may be writing to it; a copy
    // taken then can be inconsistent.
    if PathBuf::from(format!("{}.lock", lrcat.display())).exists() {
        return Err(LightroomError::InUse);
    }
    std::fs::create_dir_all(scratch)?;
    let copy = scratch.join(format!(
        "lightroom-import-{}-{}.lrcat",
        std::process::id(),
        unique_suffix()
    ));
    let wal = |p: &Path| PathBuf::from(format!("{}-wal", p.display()));
    let result = (|| {
        std::fs::copy(lrcat, &copy)?;
        if wal(lrcat).is_file() {
            std::fs::copy(wal(lrcat), wal(&copy))?;
        }
        read_copy(&copy)
    })();
    for path in [
        copy.clone(),
        wal(&copy),
        PathBuf::from(format!("{}-shm", copy.display())),
    ] {
        let _ = std::fs::remove_file(path);
    }
    result
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default()
}

/// The columns read per photo, in query order.
const PHOTO_QUERY: &str = "
    SELECT image.id_local, root.absolutePath, root.relativePathFromCatalog, folder.pathFromRoot,
           file.baseName, file.extension, image.rating, image.pick, image.colorLabels,
           image.masterImage, settings.text
    FROM Adobe_images image
    JOIN AgLibraryFile file ON file.id_local = image.rootFile
    JOIN AgLibraryFolder folder ON folder.id_local = file.folder
    JOIN AgLibraryRootFolder root ON root.id_local = folder.rootFolder
    LEFT JOIN Adobe_imageDevelopSettings settings ON settings.image = image.id_local
    ORDER BY image.id_local";

fn read_copy(copy: &Path) -> Result<LrCatalog, LightroomError> {
    // The copy is ours; read-write lets SQLite fold in a copied WAL file.
    let conn = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| LightroomError::Malformed(e.to_string()))?;
    let edited = has_column(&conn, "Adobe_imageDevelopSettings", "hasDevelopAdjustmentsEx");
    let query = if edited {
        PHOTO_QUERY.replace(
            "settings.text",
            "CASE WHEN settings.hasDevelopAdjustmentsEx = 0 THEN NULL ELSE settings.text END",
        )
    } else {
        PHOTO_QUERY.to_string()
    };
    let sql = |e: rusqlite::Error| LightroomError::Malformed(format!("not a Lightroom catalog ({e})"));
    let mut stmt = conn.prepare(&query).map_err(sql)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Row {
                image: r.get(0)?,
                absolute: r.get(1)?,
                relative_root: r.get(2)?,
                folder: r.get(3)?,
                base: r.get(4)?,
                extension: r.get(5)?,
                rating: r.get(6)?,
                pick: r.get(7)?,
                label: r.get(8)?,
                master: r.get(9)?,
                settings: r.get(10)?,
            })
        })
        .map_err(sql)?;
    let mut keywords = read_keywords(&conn);
    let mut out = LrCatalog::default();
    for row in rows {
        let row = row.map_err(sql)?;
        let settings = match row.settings.as_deref().map(parse_settings) {
            Some(Some(s)) => Some(s),
            Some(None) => {
                out.unreadable_settings += 1;
                None
            }
            None => None,
        };
        let words = keywords.remove(&row.image).unwrap_or_default();
        out.photos.push(row.into_photo(settings, words));
    }
    Ok(out)
}

/// Every image's keywords, by image id, cleaned for storing. A catalog without keyword tables
/// has none.
fn read_keywords(conn: &Connection) -> HashMap<i64, Vec<String>> {
    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    let Ok(mut stmt) = conn.prepare(
        "SELECT ki.image, k.name FROM AgLibraryKeywordImage ki
         JOIN AgLibraryKeyword k ON k.id_local = ki.tag
         WHERE k.name IS NOT NULL AND k.name != ''
         ORDER BY ki.image, k.name",
    ) else {
        return out;
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))) else {
        return out;
    };
    for (image, name) in rows.flatten() {
        // Cleaned as a typed keyword is (no separator or other control characters).
        if let Some(name) = crate::catalog::clean_keyword(&name) {
            out.entry(image).or_default().push(name);
        }
    }
    out
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!("SELECT {column} FROM {table} LIMIT 0"))
        .is_ok()
}

/// A Develop settings text, `s = { Exposure2012 = 0.5, ... }`.
fn parse_settings(text: &str) -> Option<LrSettings> {
    match lua::parse(text).ok()? {
        Lua::Table(t) => Some(t.to_settings()),
        _ => None,
    }
}

struct Row {
    image: i64,
    absolute: Option<String>,
    relative_root: Option<String>,
    folder: Option<String>,
    base: Option<String>,
    extension: Option<String>,
    rating: Option<f64>,
    pick: Option<f64>,
    label: Option<String>,
    master: Option<i64>,
    settings: Option<String>,
}

impl Row {
    fn into_photo(self, settings: Option<LrSettings>, keywords: Vec<String>) -> LrPhoto {
        let folder = self.folder.unwrap_or_default();
        let mut file = self.base.unwrap_or_default();
        if let Some(ext) = self.extension.filter(|e| !e.is_empty()) {
            file = format!("{file}.{ext}");
        }
        // Lightroom writes `/` on every system and ends folder paths with one.
        let join = |root: &str| PathBuf::from(format!("{root}{folder}{file}"));
        LrPhoto {
            path: join(&self.absolute.unwrap_or_default()),
            relative: self.relative_root.filter(|r| !r.is_empty()).map(|r| join(&r)),
            rating: self
                .rating
                .map_or(0, |r| r.clamp(0.0, f64::from(MAX_RATING)) as u8),
            flag: match self.pick {
                Some(p) if p > 0.0 => Flag::Pick,
                Some(p) if p < 0.0 => Flag::Reject,
                _ => Flag::Unflagged,
            },
            label: match self.label.as_deref().map(str::trim) {
                Some("Red") => ColorLabel::Red,
                Some("Yellow") => ColorLabel::Yellow,
                Some("Green") => ColorLabel::Green,
                Some("Blue") => ColorLabel::Blue,
                Some("Purple") => ColorLabel::Purple,
                _ => ColorLabel::None,
            },
            settings,
            virtual_copy: self.master.is_some(),
            keywords,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "rawlab-lrcat-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reads_photos_marks_and_settings_from_a_copy() {
        let dir = temp("read");
        let lrcat = dir.join("Lightroom Catalog.lrcat");
        crate::synthetic::lightroom_catalog(
            &lrcat,
            "/Volumes/Photos/",
            Some("../Photos/"),
            &[
                (
                    "2024/06/",
                    "DSC01",
                    "ARW",
                    4.0,
                    1.0,
                    "Red",
                    None,
                    Some("s = { Exposure2012 = 0.5 }"),
                    1,
                ),
                (
                    "2024/06/",
                    "DSC02",
                    "ARW",
                    0.0,
                    -1.0,
                    "",
                    None,
                    Some("s = { Exposure2012 = 0 }"),
                    0,
                ),
                (
                    "2024/06/",
                    "DSC01",
                    "ARW",
                    7.0,
                    0.0,
                    "Purple",
                    Some(1),
                    Some("s = {"),
                    1,
                ),
            ],
        )
        .unwrap();
        crate::synthetic::lightroom_keywords(
            &lrcat,
            &[(1, "Beach"), (1, "Family"), (1, "   "), (2, " Zo\u{1f}o ")],
        )
        .unwrap();
        let before = std::fs::read(&lrcat).unwrap();
        let scratch = dir.join("scratch");
        let cat = read_catalog(&lrcat, &scratch).unwrap();
        assert_eq!(std::fs::read(&lrcat).unwrap(), before, "the catalog is only read");
        assert_eq!(
            std::fs::read_dir(&scratch).unwrap().count(),
            0,
            "the copy is removed"
        );
        let p = &cat.photos;
        assert_eq!(p.len(), 3);
        assert_eq!(p[0].path, PathBuf::from("/Volumes/Photos/2024/06/DSC01.ARW"));
        assert_eq!(p[0].relative, Some(PathBuf::from("../Photos/2024/06/DSC01.ARW")));
        assert_eq!(
            (p[0].rating, p[0].flag, p[0].label),
            (4, Flag::Pick, ColorLabel::Red)
        );
        assert_eq!(p[0].settings.as_ref().unwrap().number("Exposure2012"), Some(0.5));
        assert_eq!((p[1].flag, p[1].label), (Flag::Reject, ColorLabel::None));
        assert_eq!(p[1].settings, None, "not adjusted");
        assert!(p[2].virtual_copy);
        assert_eq!(p[0].keywords, ["Beach", "Family"]);
        assert_eq!(p[1].keywords, ["Zoo"]);
        assert!(p[2].keywords.is_empty());
        assert_eq!((p[2].rating, p[2].label), (5, ColorLabel::Purple));
        assert_eq!(cat.unreadable_settings, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_photo_is_found_by_its_path_or_beside_the_catalog() {
        let dir = temp("locate");
        let photo = LrPhoto {
            path: dir.join("gone/DSC01.ARW"),
            relative: Some(PathBuf::from("Photos/DSC01.ARW")),
            rating: 0,
            flag: Flag::Unflagged,
            label: ColorLabel::None,
            settings: None,
            virtual_copy: false,
            keywords: Vec::new(),
        };
        assert_eq!(photo.locate(&dir), None);
        std::fs::create_dir_all(dir.join("Photos")).unwrap();
        std::fs::write(dir.join("Photos/DSC01.ARW"), b"raw").unwrap();
        assert_eq!(photo.locate(&dir), Some(dir.join("Photos/DSC01.ARW")));
        std::fs::create_dir_all(dir.join("gone")).unwrap();
        std::fs::write(dir.join("gone/DSC01.ARW"), b"raw").unwrap();
        assert_eq!(photo.locate(&dir), Some(dir.join("gone/DSC01.ARW")));
        // A relative recorded path is never resolved against the working directory.
        let relative = LrPhoto {
            path: PathBuf::from("Cargo.toml"),
            relative: None,
            ..photo
        };
        assert_eq!(relative.locate(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_files_are_refused() {
        let dir = temp("refuse");
        assert!(matches!(
            read_catalog(&dir.join("x.db"), &dir),
            Err(LightroomError::NotCatalog)
        ));
        let open = dir.join("open.lrcat");
        std::fs::write(&open, b"x").unwrap();
        std::fs::write(dir.join("open.lrcat.lock"), b"").unwrap();
        assert!(matches!(
            read_catalog(&open, &dir.join("s")),
            Err(LightroomError::InUse)
        ));
        let not_sqlite = dir.join("broken.lrcat");
        std::fs::write(&not_sqlite, b"not a database").unwrap();
        assert!(matches!(
            read_catalog(&not_sqlite, &dir.join("s")),
            Err(LightroomError::Malformed(_))
        ));
        let empty = dir.join("empty.lrcat");
        Connection::open(&empty)
            .unwrap()
            .execute_batch("CREATE TABLE t (x)")
            .unwrap();
        assert!(matches!(
            read_catalog(&empty, &dir.join("s")),
            Err(LightroomError::Malformed(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
