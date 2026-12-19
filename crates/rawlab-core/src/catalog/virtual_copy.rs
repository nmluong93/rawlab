//! Virtual copies: a second version of a photo, with its own edits, marks and history, that
//! renders from the same original. Nothing is written next to the original; a copy is only
//! a catalog row.

use rusqlite::{OptionalExtension, params};

use super::store::unix_now;
use super::{Catalog, CatalogError, PhotoId};

impl Catalog {
    /// Make a virtual copy of photo `id`, starting from its current edits and keywords (its
    /// rating, flag and label start empty). A copy of a copy copies the same original. Its
    /// name is the next free "Copy N" of that original.
    pub fn create_virtual_copy(&mut self, id: PhotoId) -> Result<PhotoId, CatalogError> {
        let tx = self.conn.savepoint()?;
        let original: i64 = tx
            .query_row(
                "SELECT COALESCE(copy_of, id) FROM photos WHERE id = ?1",
                [id.0],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(CatalogError::NotFound(id.0))?;
        let taken: Vec<String> = {
            let mut stmt = tx.prepare("SELECT copy_name FROM photos WHERE copy_of = ?1")?;
            stmt.query_map([original], |r| r.get::<_, Option<String>>(0))?
                .filter_map(|n| n.transpose())
                .collect::<Result<_, _>>()?
        };
        let name = (1..)
            .map(|n| format!("Copy {n}"))
            .find(|n| !taken.contains(n))
            .expect("some number is free");
        tx.execute(
            "INSERT INTO photos (path, file_name, file_size, camera, lens, captured_at, imported_at,
                 recipe, edited_at, copy_of, copy_name)
             SELECT 'virtual-copy:' || lower(hex(randomblob(16))), file_name, file_size, camera,
                 lens, captured_at, ?2, src.recipe, src.edited_at, ?3, ?4
             FROM photos src WHERE src.id = ?1",
            params![id.0, unix_now(), original, name],
        )?;
        let copy = PhotoId(tx.last_insert_rowid());
        tx.execute(
            "INSERT INTO thumbnails (photo_id, jpeg) SELECT ?2, jpeg FROM thumbnails WHERE photo_id = ?1",
            params![id.0, copy.0],
        )?;
        tx.execute(
            "INSERT INTO photo_keywords (photo_id, keyword_id)
             SELECT ?2, keyword_id FROM photo_keywords WHERE photo_id = ?1",
            params![id.0, copy.0],
        )?;
        tx.commit()?;
        Ok(copy)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::catalog::{Flag, NewPhoto};
    use crate::recipe::EditRecipe;

    fn catalog_with_one() -> (Catalog, PhotoId) {
        let mut c = Catalog::open_in_memory().unwrap();
        let photo = NewPhoto {
            path: PathBuf::from("/p/DSC01.ARW"),
            file_size: 7,
            captured: Some("2024:06:15 10:00:00".into()),
            ..Default::default()
        };
        let id = c.add(&photo, Some(&[1, 2, 3])).unwrap().0;
        (c, id)
    }

    #[test]
    fn a_copy_renders_the_same_original_with_its_own_edits_and_marks() {
        let (mut c, id) = catalog_with_one();
        let warm = EditRecipe {
            exposure: 0.5,
            ..EditRecipe::default()
        };
        c.save_recipe(id, &warm).unwrap();
        c.add_keywords(&[id], &["Beach".to_string()]).unwrap();
        c.set_flag(&[id], Flag::Pick).unwrap();

        let copy = c.create_virtual_copy(id).unwrap();
        let photos = c.photos().unwrap();
        let (a, b) = (&photos[0], &photos[1]);
        assert_eq!(b.id, copy);
        assert_eq!(b.path, a.path, "the copy renders the same original");
        assert_eq!(b.copy, Some((id, "Copy 1".to_string())));
        assert_eq!(b.display_name(), "DSC01.ARW (Copy 1)");
        assert_eq!(a.copy, None);
        assert_eq!(b.keywords, ["Beach"]);
        assert_eq!(b.flag, Flag::Unflagged, "marks start empty");
        assert!(b.has_thumbnail && b.edited);
        assert_eq!(c.recipe(copy).unwrap().exposure, 0.5, "it starts from the edits");

        // Its edits are its own.
        c.save_recipe(copy, &EditRecipe::default()).unwrap();
        assert_eq!(c.recipe(id).unwrap().exposure, 0.5);
        assert_eq!(
            c.find(&a.path).unwrap(),
            Some(id),
            "the path still finds the original"
        );
    }

    #[test]
    fn copies_are_numbered_per_original_and_go_with_it() {
        let (mut c, id) = catalog_with_one();
        let one = c.create_virtual_copy(id).unwrap();
        let two = c.create_virtual_copy(one).unwrap();
        assert_eq!(
            c.photo(two).unwrap().copy,
            Some((id, "Copy 2".to_string())),
            "a copy of a copy"
        );
        c.remove(one).unwrap();
        assert_eq!(
            c.photo(id).unwrap().copy,
            None,
            "removing a copy keeps the original"
        );
        let again = c.create_virtual_copy(id).unwrap();
        assert_eq!(
            c.photo(again).unwrap().copy.unwrap().1,
            "Copy 1",
            "the free number is reused"
        );
        c.remove(id).unwrap();
        assert!(
            c.photos().unwrap().is_empty(),
            "removing the original removes its copies"
        );
        assert!(matches!(
            c.create_virtual_copy(id),
            Err(CatalogError::NotFound(_))
        ));
    }
}
