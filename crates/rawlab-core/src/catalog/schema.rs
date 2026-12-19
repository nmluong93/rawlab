//! The catalog's table layout. `PRAGMA user_version` holds the schema version; each step in
//! [`MIGRATIONS`] moves a catalog up by one, so older catalogs are upgraded in place and a
//! catalog from a newer build is refused instead of being damaged.

use rusqlite::{Connection, TransactionBehavior};

use super::CatalogError;

/// Each entry upgrades the schema from version `i` to `i + 1`. Never edit a shipped entry; add
/// a new one.
pub(super) const MIGRATIONS: &[&str] = &[
    // 0 -> 1: photos and their thumbnails.
    "CREATE TABLE photos (
        id            INTEGER PRIMARY KEY,
        -- Absolute path of the original. The original is only ever read.
        path          TEXT NOT NULL UNIQUE,
        file_name     TEXT NOT NULL,
        file_size     INTEGER NOT NULL,
        camera        TEXT,
        lens          TEXT,
        -- As the camera wrote it: 'YYYY:MM:DD HH:MM:SS', which sorts by time as text.
        captured_at   TEXT,
        imported_at   INTEGER NOT NULL,
        -- The EditRecipe as JSON; NULL until the photo is first edited.
        recipe        TEXT,
        edited_at     INTEGER
    );
    CREATE INDEX photos_captured ON photos (captured_at, file_name);
    CREATE TABLE thumbnails (
        photo_id      INTEGER PRIMARY KEY REFERENCES photos (id) ON DELETE CASCADE,
        jpeg          BLOB NOT NULL
    );",
    // 1 -> 2: the library's identity, so a library found under another folder or volume name
    // is recognised as the same one. Photo paths inside the library folder become relative to
    // it (rewritten in Rust when the catalog is opened, see `Catalog::open`).
    "CREATE TABLE library (
        id            TEXT NOT NULL
    );
    INSERT INTO library (id) VALUES (lower(hex(randomblob(16))));",
    // 2 -> 3: a copied photo keeps the name it had on the card (its copy may be renamed on a
    // clash), so a card imported again finds it by that name, size and capture time.
    "ALTER TABLE photos ADD COLUMN source_name TEXT;
     CREATE INDEX photos_same ON photos (file_size, captured_at);",
    // 3 -> 4: star rating (0 to 5) and pick flag (0 none, 1 pick, -1 reject).
    "ALTER TABLE photos ADD COLUMN rating INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE photos ADD COLUMN flag INTEGER NOT NULL DEFAULT 0;",
    // 4 -> 5: each photo's edit history (JSON) and its named snapshots.
    "CREATE TABLE history (
        photo_id      INTEGER PRIMARY KEY REFERENCES photos (id) ON DELETE CASCADE,
        json          TEXT NOT NULL
    );
    CREATE TABLE snapshots (
        id            INTEGER PRIMARY KEY,
        photo_id      INTEGER NOT NULL REFERENCES photos (id) ON DELETE CASCADE,
        name          TEXT NOT NULL,
        -- The EditRecipe as JSON.
        recipe        TEXT NOT NULL,
        created_at    INTEGER NOT NULL
    );
    CREATE INDEX snapshots_photo ON snapshots (photo_id, id);",
    // 5 -> 6: color label (0 none, 1 red, 2 yellow, 3 green, 4 blue, 5 purple).
    "ALTER TABLE photos ADD COLUMN label INTEGER NOT NULL DEFAULT 0;",
    // 6 -> 7: keywords, shared by name (case does not matter), and which photos carry them.
    // `key` is the name folded by `keywords::keyword_key` (all of Unicode, not only ASCII as
    // SQLite's NOCASE would). A keyword no photo carries any more is deleted by the trigger.
    "CREATE TABLE keywords (
        id            INTEGER PRIMARY KEY,
        name          TEXT NOT NULL,
        key           TEXT NOT NULL UNIQUE
    );
    CREATE TABLE photo_keywords (
        photo_id      INTEGER NOT NULL REFERENCES photos (id) ON DELETE CASCADE,
        keyword_id    INTEGER NOT NULL REFERENCES keywords (id) ON DELETE CASCADE,
        PRIMARY KEY (photo_id, keyword_id)
    ) WITHOUT ROWID;
    CREATE INDEX photo_keywords_keyword ON photo_keywords (keyword_id);
    CREATE TRIGGER keywords_unused AFTER DELETE ON photo_keywords
    WHEN NOT EXISTS (SELECT 1 FROM photo_keywords WHERE keyword_id = OLD.keyword_id)
    BEGIN
        DELETE FROM keywords WHERE id = OLD.keyword_id;
    END;",
    // 7 -> 8: collections, sets of photos the user gathers by hand. `key` folds the name like
    // a keyword's, so two collections cannot differ only in case.
    "CREATE TABLE collections (
        id            INTEGER PRIMARY KEY,
        name          TEXT NOT NULL,
        key           TEXT NOT NULL UNIQUE
    );
    CREATE TABLE collection_photos (
        collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
        photo_id      INTEGER NOT NULL REFERENCES photos (id) ON DELETE CASCADE,
        PRIMARY KEY (collection_id, photo_id)
    ) WITHOUT ROWID;
    CREATE INDEX collection_photos_photo ON collection_photos (photo_id);",
    // 8 -> 9: smart collections: their rules as versioned JSON (NULL: filled by hand).
    "ALTER TABLE collections ADD COLUMN rules TEXT;",
    // 9 -> 10: virtual copies: a second photo row with its own edits and marks for the same
    // original. `copy_of` is the photo it copies (deleting that deletes its copies); its
    // `path` is a unique placeholder that is never read as a file (the query reads the
    // original's path instead), so `path` stays unique for originals.
    "ALTER TABLE photos ADD COLUMN copy_of INTEGER REFERENCES photos (id) ON DELETE CASCADE;
    ALTER TABLE photos ADD COLUMN copy_name TEXT;
    CREATE UNIQUE INDEX photos_copy_of ON photos (copy_of, copy_name);",
];

/// The schema version this build writes.
pub(super) const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

/// The schema version stored in `conn`, refusing one newer than this build knows. Called
/// before anything else touches the file, so a refused catalog is left exactly as it was.
pub(super) fn check_version(conn: &Connection) -> Result<u32, CatalogError> {
    let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(CatalogError::NewerVersion(version));
    }
    Ok(version)
}

/// Bring `conn` up to [`SCHEMA_VERSION`], in one transaction.
///
/// The transaction takes the write lock up front and reads the version again inside it, so
/// two connections opening a new catalog at once never both run the same migration.
pub(super) fn migrate(conn: &mut Connection) -> Result<(), CatalogError> {
    if check_version(conn)? == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = check_version(&tx)?;
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    for step in &MIGRATIONS[version as usize..] {
        tx.execute_batch(step)?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}
