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
    // 1 -> 2: star rating (0 to 5) and pick flag (0 none, 1 pick, -1 reject).
    "ALTER TABLE photos ADD COLUMN rating INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE photos ADD COLUMN flag INTEGER NOT NULL DEFAULT 0;",
    // 2 -> 3: each photo's edit history (JSON) and its named snapshots.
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
