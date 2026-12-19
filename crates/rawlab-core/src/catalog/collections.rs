//! Collections: sets of photos the user gathers by hand ("Portfolio", "Wedding picks"). A
//! photo can be in any number of them; deleting a collection leaves its photos in the
//! catalog. Names are unique ignoring case, by the same rule as keywords.

use rusqlite::params;

use super::keywords::{clean_keyword, keyword_key};
use super::{Catalog, CatalogError, PhotoId};

/// A collection's row id in the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CollectionId(pub i64);

/// One collection, without its photos (each [`super::CatalogPhoto`] lists its collections).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
}

/// The collection ids of one photo as the photo query returns them, ascending.
pub(super) fn split_collections(joined: Option<String>) -> Vec<CollectionId> {
    let mut ids: Vec<CollectionId> = joined
        .iter()
        .flat_map(|j| j.split(','))
        .filter_map(|n| n.parse().ok().map(CollectionId))
        .collect();
    ids.sort();
    ids
}

/// `raw` cleaned as a name (like a keyword: no control characters, trimmed, cut short).
fn clean_name(raw: &str) -> Result<String, CatalogError> {
    clean_keyword(raw).ok_or(CatalogError::EmptyCollectionName)
}

/// A unique-key clash on `name` becomes [`CatalogError::CollectionExists`].
fn name_clash(e: rusqlite::Error, name: &str) -> CatalogError {
    match e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
            CatalogError::CollectionExists(name.to_string())
        }
        e => e.into(),
    }
}

impl Catalog {
    /// Every collection, sorted by name ignoring case.
    pub fn collections(&self) -> Result<Vec<Collection>, CatalogError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name FROM collections ORDER BY key, id")?;
        let rows = stmt.query_map([], |r| {
            Ok(Collection {
                id: CollectionId(r.get(0)?),
                name: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// A new collection holding the photos `ids` (those still in the catalog), in one
    /// transaction. Refused when the name is empty or another collection has it.
    pub fn create_collection(&mut self, name: &str, ids: &[PhotoId]) -> Result<Collection, CatalogError> {
        let name = clean_name(name)?;
        let tx = self.conn.savepoint()?;
        tx.execute(
            "INSERT INTO collections (name, key) VALUES (?1, ?2)",
            params![name, keyword_key(&name)],
        )
        .map_err(|e| name_clash(e, &name))?;
        let id = CollectionId(tx.last_insert_rowid());
        link(&tx, id, ids)?;
        tx.commit()?;
        Ok(Collection { id, name })
    }

    /// Give a collection a new name, under the same rules as [`Catalog::create_collection`].
    pub fn rename_collection(&mut self, id: CollectionId, name: &str) -> Result<Collection, CatalogError> {
        let name = clean_name(name)?;
        let changed = self
            .conn
            .execute(
                "UPDATE collections SET name = ?2, key = ?3 WHERE id = ?1",
                params![id.0, name, keyword_key(&name)],
            )
            .map_err(|e| name_clash(e, &name))?;
        if changed == 0 {
            return Err(CatalogError::CollectionNotFound);
        }
        Ok(Collection { id, name })
    }

    /// Delete a collection; its photos stay in the catalog.
    pub fn delete_collection(&mut self, id: CollectionId) -> Result<(), CatalogError> {
        self.conn
            .execute("DELETE FROM collections WHERE id = ?1", [id.0])?;
        Ok(())
    }

    /// Put the photos `ids` in a collection (those already in it, or no longer in the
    /// catalog, are skipped), in one transaction. Returns how many went in.
    pub fn add_to_collection(&mut self, id: CollectionId, ids: &[PhotoId]) -> Result<usize, CatalogError> {
        let tx = self.conn.savepoint()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM collections WHERE id = ?1)",
            [id.0],
            |r| r.get(0),
        )?;
        if !exists {
            return Err(CatalogError::CollectionNotFound);
        }
        let added = link(&tx, id, ids)?;
        tx.commit()?;
        Ok(added)
    }

    /// Take the photos `ids` out of a collection (they stay in the catalog).
    pub fn remove_from_collection(&mut self, id: CollectionId, ids: &[PhotoId]) -> Result<(), CatalogError> {
        let tx = self.conn.savepoint()?;
        {
            let mut unlink =
                tx.prepare("DELETE FROM collection_photos WHERE collection_id = ?1 AND photo_id = ?2")?;
            for p in ids {
                unlink.execute(params![id.0, p.0])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

/// Link photos to a collection that exists, skipping ones already in it or removed meanwhile
/// (their foreign key fails). Returns how many were linked.
fn link(conn: &rusqlite::Connection, id: CollectionId, ids: &[PhotoId]) -> Result<usize, CatalogError> {
    let mut add = conn.prepare(
        "INSERT INTO collection_photos (collection_id, photo_id) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
    )?;
    let mut added = 0;
    for p in ids {
        match add.execute(params![id.0, p.0]) {
            Ok(n) => added += n,
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::catalog::NewPhoto;

    fn catalog_with(n: usize) -> (Catalog, Vec<PhotoId>) {
        let mut c = Catalog::open_in_memory().unwrap();
        let ids = (0..n)
            .map(|i| {
                let photo = NewPhoto {
                    path: PathBuf::from(format!("/p/{i}.ARW")),
                    file_size: 1,
                    ..Default::default()
                };
                c.add(&photo, None).unwrap().0
            })
            .collect();
        (c, ids)
    }

    fn members(c: &Catalog) -> Vec<Vec<CollectionId>> {
        c.photos().unwrap().into_iter().map(|p| p.collections).collect()
    }

    #[test]
    fn photos_list_the_collections_they_are_in() {
        let (mut c, ids) = catalog_with(3);
        let a = c.create_collection("  Portfolio ", &ids[..2]).unwrap();
        assert_eq!(a.name, "Portfolio");
        let b = c.create_collection("Alps", &[ids[1], PhotoId(999)]).unwrap();
        assert_eq!(
            c.add_to_collection(a.id, &ids[1..]).unwrap(),
            1,
            "one was in already"
        );
        assert_eq!(members(&c), [vec![a.id], vec![a.id, b.id], vec![a.id]]);
        assert_eq!(c.collections().unwrap(), [b.clone(), a.clone()], "sorted by name");
        c.remove_from_collection(a.id, &ids[..2]).unwrap();
        assert_eq!(members(&c), [vec![], vec![b.id], vec![a.id]]);
        assert_eq!(c.photo(ids[2]).unwrap().collections, [a.id]);
    }

    #[test]
    fn names_are_unique_ignoring_case_and_never_empty() {
        let (mut c, _) = catalog_with(0);
        let a = c.create_collection("Élan", &[]).unwrap();
        assert!(matches!(
            c.create_collection("élan", &[]),
            Err(CatalogError::CollectionExists(n)) if n == "élan"
        ));
        assert!(matches!(
            c.create_collection(" \u{7} ", &[]),
            Err(CatalogError::EmptyCollectionName)
        ));
        let b = c.create_collection("Beach", &[]).unwrap();
        assert!(matches!(
            c.rename_collection(b.id, "ÉLAN"),
            Err(CatalogError::CollectionExists(_))
        ));
        assert_eq!(
            c.rename_collection(a.id, "élan").unwrap().name,
            "élan",
            "own name, new case"
        );
        assert!(matches!(
            c.rename_collection(CollectionId(999), "x"),
            Err(CatalogError::CollectionNotFound)
        ));
    }

    #[test]
    fn deleting_a_collection_keeps_its_photos_and_removing_a_photo_leaves_the_collection() {
        let (mut c, ids) = catalog_with(2);
        let a = c.create_collection("A", &ids).unwrap();
        c.remove(ids[0]).unwrap();
        assert_eq!(members(&c), [vec![a.id]]);
        c.delete_collection(a.id).unwrap();
        assert!(c.collections().unwrap().is_empty());
        assert_eq!(c.photos().unwrap().len(), 1);
        assert_eq!(members(&c), [Vec::<CollectionId>::new()]);
        assert!(matches!(
            c.add_to_collection(a.id, &ids),
            Err(CatalogError::CollectionNotFound)
        ));
    }
}
