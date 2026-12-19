//! Collections: sets of photos the user gathers by hand ("Portfolio", "Wedding picks"), or
//! smart ones that rules fill (see `smart.rs`). A photo can be in any number of them;
//! deleting a collection leaves its photos in the catalog. Names are unique ignoring case, by
//! the same rule as keywords.

use rusqlite::params;

use super::keywords::{clean_keyword, keyword_key};
use super::smart::SmartRules;
use super::{Catalog, CatalogError, CatalogPhoto, PhotoId};

/// A collection's row id in the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CollectionId(pub i64);

/// One collection, without its photos (each [`super::CatalogPhoto`] lists the hand-made
/// collections it is in; a smart collection's photos are the ones its rules match).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: CollectionId,
    pub name: String,
    pub kind: CollectionKind,
}

impl Collection {
    /// Whether `photo` is in this collection: put there by hand, or matched by its rules
    /// (rules from a newer build match nothing). For many photos use [`Self::member_test`].
    pub fn contains(&self, photo: &CatalogPhoto) -> bool {
        self.member_test()(photo)
    }

    /// A test of membership prepared once, for checking many photos.
    pub fn member_test(&self) -> impl Fn(&CatalogPhoto) -> bool + '_ {
        let matcher = match &self.kind {
            CollectionKind::Smart(rules) => Some(rules.matcher()),
            _ => None,
        };
        move |photo| match (&self.kind, &matcher) {
            (CollectionKind::Manual, _) => photo.collections.contains(&self.id),
            (CollectionKind::Smart(_), Some(m)) => m.matches(photo),
            _ => false,
        }
    }

    /// A collection filled by hand.
    pub fn manual(id: CollectionId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            kind: CollectionKind::Manual,
        }
    }
}

/// How a collection gets its photos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionKind {
    /// The user adds and removes photos.
    Manual,
    /// Rules pick the photos.
    Smart(SmartRules),
    /// Smart rules this build cannot read (from a newer build): kept as they are, never
    /// rewritten, and matching no photo here.
    Unreadable,
}

impl CollectionKind {
    fn from_rules(rules: Option<String>) -> Self {
        match rules {
            None => CollectionKind::Manual,
            Some(text) => {
                SmartRules::from_json(&text).map_or(CollectionKind::Unreadable, CollectionKind::Smart)
            }
        }
    }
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
            .prepare("SELECT id, name, rules FROM collections ORDER BY key, id")?;
        let rows = stmt.query_map([], |r| {
            Ok(Collection {
                id: CollectionId(r.get(0)?),
                name: r.get(1)?,
                kind: CollectionKind::from_rules(r.get(2)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn collection(&self, id: CollectionId) -> Result<Collection, CatalogError> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row("SELECT name, rules FROM collections WHERE id = ?1", [id.0], |r| {
                Ok(Collection {
                    id,
                    name: r.get(0)?,
                    kind: CollectionKind::from_rules(r.get(1)?),
                })
            })
            .optional()?
            .ok_or(CatalogError::CollectionNotFound)
    }

    /// A new smart collection whose photos are the ones `rules` match.
    pub fn create_smart_collection(
        &mut self,
        name: &str,
        rules: &SmartRules,
    ) -> Result<Collection, CatalogError> {
        let name = clean_name(name)?;
        self.conn
            .execute(
                "INSERT INTO collections (name, key, rules) VALUES (?1, ?2, ?3)",
                params![name, keyword_key(&name), rules.to_json()],
            )
            .map_err(|e| name_clash(e, &name))?;
        let id = CollectionId(self.conn.last_insert_rowid());
        self.collection(id)
    }

    /// Replace a smart collection's rules. Refused for a hand-made collection, and for rules
    /// from a newer build (they are never overwritten).
    pub fn set_collection_rules(
        &mut self,
        id: CollectionId,
        rules: &SmartRules,
    ) -> Result<Collection, CatalogError> {
        if !matches!(self.collection(id)?.kind, CollectionKind::Smart(_)) {
            return Err(CatalogError::NotSmartCollection);
        }
        self.conn.execute(
            "UPDATE collections SET rules = ?2 WHERE id = ?1",
            params![id.0, rules.to_json()],
        )?;
        self.collection(id)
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
        Ok(Collection::manual(id, name))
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
        self.collection(id)
    }

    /// Delete a collection; its photos stay in the catalog.
    pub fn delete_collection(&mut self, id: CollectionId) -> Result<(), CatalogError> {
        match self
            .conn
            .execute("DELETE FROM collections WHERE id = ?1", [id.0])?
        {
            0 => Err(CatalogError::CollectionNotFound),
            _ => Ok(()),
        }
    }

    /// Put the photos `ids` in a collection (those already in it, or no longer in the
    /// catalog, are skipped), in one transaction. Returns how many went in. Refused for a
    /// smart collection, whose rules pick its photos.
    pub fn add_to_collection(&mut self, id: CollectionId, ids: &[PhotoId]) -> Result<usize, CatalogError> {
        if self.collection(id)?.kind != CollectionKind::Manual {
            return Err(CatalogError::SmartCollection);
        }
        let tx = self.conn.savepoint()?;
        let added = link(&tx, id, ids)?;
        tx.commit()?;
        Ok(added)
    }

    /// Take the photos `ids` out of a collection (they stay in the catalog).
    pub fn remove_from_collection(&mut self, id: CollectionId, ids: &[PhotoId]) -> Result<(), CatalogError> {
        if self.collection(id)?.kind != CollectionKind::Manual {
            return Err(CatalogError::SmartCollection);
        }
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
        assert!(matches!(
            c.delete_collection(a.id),
            Err(CatalogError::CollectionNotFound)
        ));
        assert!(c.collections().unwrap().is_empty());
        assert_eq!(c.photos().unwrap().len(), 1);
        assert_eq!(members(&c), [Vec::<CollectionId>::new()]);
        assert!(matches!(
            c.add_to_collection(a.id, &ids),
            Err(CatalogError::CollectionNotFound)
        ));
    }

    #[test]
    fn smart_collections_keep_rules_and_take_no_photos_by_hand() {
        use crate::catalog::smart::{Matching, Rule};
        let (mut c, ids) = catalog_with(1);
        let rules = SmartRules {
            matching: Matching::Any,
            rules: vec![Rule::Edited { edited: true }],
            ..SmartRules::default()
        };
        let s = c.create_smart_collection("Edited", &rules).unwrap();
        assert_eq!(s.kind, CollectionKind::Smart(rules.clone()));
        assert_eq!(c.collections().unwrap(), std::slice::from_ref(&s));
        assert!(matches!(
            c.add_to_collection(s.id, &ids),
            Err(CatalogError::SmartCollection)
        ));
        assert!(matches!(
            c.remove_from_collection(s.id, &ids),
            Err(CatalogError::SmartCollection)
        ));
        let more = SmartRules {
            rules: vec![Rule::Edited { edited: false }],
            ..rules
        };
        assert_eq!(
            c.set_collection_rules(s.id, &more).unwrap().kind,
            CollectionKind::Smart(more.clone())
        );
        assert_eq!(
            c.rename_collection(s.id, "Not edited").unwrap().kind,
            CollectionKind::Smart(more.clone())
        );
        let manual = c.create_collection("Picks", &[]).unwrap();
        assert!(matches!(
            c.set_collection_rules(manual.id, &more),
            Err(CatalogError::NotSmartCollection)
        ));
    }

    #[test]
    fn rules_from_a_newer_build_are_kept_untouched() {
        let (mut c, _) = catalog_with(0);
        let s = c
            .create_smart_collection("Future", &SmartRules::default())
            .unwrap();
        let newer = r#"{"version":99,"matching":"all","rules":[{"field":"faces"}]}"#;
        c.conn
            .execute(
                "UPDATE collections SET rules = ?1 WHERE id = ?2",
                params![newer, s.id.0],
            )
            .unwrap();
        assert_eq!(c.collections().unwrap()[0].kind, CollectionKind::Unreadable);
        assert!(matches!(
            c.set_collection_rules(s.id, &SmartRules::default()),
            Err(CatalogError::NotSmartCollection)
        ));
        let stored: String = c
            .conn
            .query_row("SELECT rules FROM collections", [], |r| r.get(0))
            .unwrap();
        assert_eq!(stored, newer);
    }
}
