//! Each photo's edit history and its snapshots (named recipes), kept beside its recipe so
//! undo survives closing the photo and restarting the app.

use rusqlite::{OptionalExtension, params};

use super::store::unix_now;
use super::{Catalog, CatalogError, PhotoId};
use crate::history::EditHistory;
use crate::recipe::EditRecipe;

/// A snapshot's row id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SnapshotId(pub i64);

/// A named recipe of one photo.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub id: SnapshotId,
    pub name: String,
    pub recipe: EditRecipe,
}

impl Catalog {
    /// The photo's stored history, if any. A history that cannot be read (broken, or made by
    /// a newer build) is an error; callers start a new one instead.
    pub fn history(&self, id: PhotoId) -> Result<Option<EditHistory>, CatalogError> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT json FROM history WHERE photo_id = ?1", [id.0], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(json.map(|j| EditHistory::from_json(&j)).transpose()?)
    }

    /// Store the photo's history, replacing the one before.
    pub fn save_history(&self, id: PhotoId, history: &EditHistory) -> Result<(), CatalogError> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO history (photo_id, json) VALUES (?1, ?2)",
                params![id.0, history.to_json()],
            )
            .map_err(|e| not_found_on_fk(e, id))?;
        Ok(())
    }

    /// The photo's snapshots, oldest first. Ones that cannot be read are left out.
    pub fn snapshots(&self, id: PhotoId) -> Result<Vec<Snapshot>, CatalogError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, recipe FROM snapshots WHERE photo_id = ?1 ORDER BY id")?;
        let rows = stmt.query_map([id.0], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (sid, name, json) = row?;
            // A snapshot from a newer build is kept in the catalog but not offered here.
            if let Ok(recipe) = EditRecipe::from_json(&json) {
                out.push(Snapshot {
                    id: SnapshotId(sid),
                    name,
                    recipe,
                });
            }
        }
        Ok(out)
    }

    /// Store a snapshot of `recipe` for the photo.
    pub fn add_snapshot(
        &self,
        id: PhotoId,
        name: &str,
        recipe: &EditRecipe,
    ) -> Result<SnapshotId, CatalogError> {
        self.conn
            .execute(
                "INSERT INTO snapshots (photo_id, name, recipe, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id.0, name, recipe.to_json(), unix_now()],
            )
            .map_err(|e| not_found_on_fk(e, id))?;
        Ok(SnapshotId(self.conn.last_insert_rowid()))
    }

    pub fn remove_snapshot(&self, snapshot: SnapshotId) -> Result<(), CatalogError> {
        self.conn
            .execute("DELETE FROM snapshots WHERE id = ?1", [snapshot.0])?;
        Ok(())
    }
}

/// A write for a photo that is gone fails its foreign key: report it as not found.
fn not_found_on_fk(e: rusqlite::Error, id: PhotoId) -> CatalogError {
    match e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
            CatalogError::NotFound(id.0)
        }
        other => other.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::catalog::NewPhoto;

    fn catalog() -> (Catalog, PhotoId) {
        let mut cat = Catalog::open_in_memory().unwrap();
        let photo = NewPhoto {
            path: PathBuf::from("/photos/DSC0001.ARW"),
            ..NewPhoto::default()
        };
        let id = cat.add(&photo, None).unwrap().0;
        (cat, id)
    }

    #[test]
    fn history_is_stored_and_replaced() {
        let (cat, id) = catalog();
        assert_eq!(cat.history(id).unwrap(), None);
        let mut h = EditHistory::new("Opened", EditRecipe::default());
        cat.save_history(id, &h).unwrap();
        h.record(
            "Exposure".into(),
            EditRecipe {
                exposure: 1.0,
                ..EditRecipe::default()
            },
            true,
        );
        cat.save_history(id, &h).unwrap();
        assert_eq!(cat.history(id).unwrap(), Some(h));
    }

    #[test]
    fn history_and_snapshots_go_with_the_photo() {
        let (cat, id) = catalog();
        cat.save_history(id, &EditHistory::new("Opened", EditRecipe::default()))
            .unwrap();
        cat.add_snapshot(id, "Before crop", &EditRecipe::default())
            .unwrap();
        cat.remove(id).unwrap();
        assert_eq!(cat.history(id).unwrap(), None);
        assert!(cat.snapshots(id).unwrap().is_empty());
        assert!(matches!(
            cat.save_history(id, &EditHistory::new("Opened", EditRecipe::default())),
            Err(CatalogError::NotFound(_))
        ));
    }

    #[test]
    fn snapshots_are_listed_in_order_and_removed() {
        let (cat, id) = catalog();
        let warm = EditRecipe {
            vibrance: 30.0,
            ..EditRecipe::default()
        };
        let a = cat.add_snapshot(id, "Plain", &EditRecipe::default()).unwrap();
        cat.add_snapshot(id, "Warm", &warm).unwrap();
        let list = cat.snapshots(id).unwrap();
        assert_eq!(
            list.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["Plain", "Warm"]
        );
        assert_eq!(list[1].recipe, warm);
        cat.remove_snapshot(a).unwrap();
        assert_eq!(cat.snapshots(id).unwrap().len(), 1);
    }

    #[test]
    fn snapshots_from_a_newer_build_are_left_out() {
        let (cat, id) = catalog();
        cat.conn
            .execute(
                "INSERT INTO snapshots (photo_id, name, recipe, created_at) VALUES (?1, 'x', '{\"process_version\":99}', 0)",
                [id.0],
            )
            .unwrap();
        assert!(cat.snapshots(id).unwrap().is_empty());
    }

    #[test]
    fn unreadable_history_is_an_error_not_a_crash() {
        let (cat, id) = catalog();
        cat.conn
            .execute(
                "INSERT INTO history (photo_id, json) VALUES (?1, 'broken')",
                [id.0],
            )
            .unwrap();
        assert!(cat.history(id).is_err());
    }
}
