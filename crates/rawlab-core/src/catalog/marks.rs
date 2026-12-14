//! Star ratings and pick/reject flags: the marks a photographer sets while culling.

use rusqlite::params;

use super::{Catalog, CatalogError, PhotoId};

/// The highest star rating.
pub const MAX_RATING: u8 = 5;

/// A photo's pick flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Flag {
    #[default]
    Unflagged,
    Pick,
    Reject,
}

impl Flag {
    /// The value stored in the `flag` column.
    fn to_db(self) -> i64 {
        match self {
            Flag::Unflagged => 0,
            Flag::Pick => 1,
            Flag::Reject => -1,
        }
    }

    /// Read the `flag` column; an unknown value counts as unflagged.
    pub(super) fn from_db(v: i64) -> Self {
        match v {
            1 => Flag::Pick,
            -1 => Flag::Reject,
            _ => Flag::Unflagged,
        }
    }
}

impl Catalog {
    /// Set the star rating of every photo in `ids` (clamped to [`MAX_RATING`]), in one
    /// transaction. Photos no longer in the catalog are skipped.
    pub fn set_rating(&mut self, ids: &[PhotoId], rating: u8) -> Result<(), CatalogError> {
        self.update_each(
            ids,
            "UPDATE photos SET rating = ?1 WHERE id = ?2",
            rating.min(MAX_RATING) as i64,
        )
    }

    /// Set the pick flag of every photo in `ids`, in one transaction.
    pub fn set_flag(&mut self, ids: &[PhotoId], flag: Flag) -> Result<(), CatalogError> {
        self.update_each(ids, "UPDATE photos SET flag = ?1 WHERE id = ?2", flag.to_db())
    }

    fn update_each(&mut self, ids: &[PhotoId], sql: &str, value: i64) -> Result<(), CatalogError> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare(sql)?;
            for id in ids {
                stmt.execute(params![value, id.0])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::catalog::NewPhoto;

    fn catalog_with(n: usize) -> (Catalog, Vec<PhotoId>) {
        let mut cat = Catalog::open_in_memory().unwrap();
        let ids = (0..n)
            .map(|i| {
                let photo = NewPhoto {
                    path: PathBuf::from(format!("/photos/DSC{i:04}.ARW")),
                    ..NewPhoto::default()
                };
                cat.add(&photo, None).unwrap().0
            })
            .collect();
        (cat, ids)
    }

    #[test]
    fn new_photos_are_unrated_and_unflagged() {
        let (cat, ids) = catalog_with(1);
        let p = cat.photo(ids[0]).unwrap();
        assert_eq!((p.rating, p.flag), (0, Flag::Unflagged));
    }

    #[test]
    fn rating_is_set_for_each_photo_and_clamped() {
        let (mut cat, ids) = catalog_with(3);
        cat.set_rating(&ids[..2], 4).unwrap();
        cat.set_rating(&ids[2..], 9).unwrap();
        let ratings: Vec<u8> = cat.photos().unwrap().iter().map(|p| p.rating).collect();
        assert_eq!(ratings, vec![4, 4, MAX_RATING]);
        cat.set_rating(&ids[..1], 0).unwrap();
        assert_eq!(cat.photo(ids[0]).unwrap().rating, 0);
    }

    #[test]
    fn flags_round_trip_through_the_catalog() {
        let (mut cat, ids) = catalog_with(3);
        cat.set_flag(&ids[..1], Flag::Pick).unwrap();
        cat.set_flag(&ids[1..2], Flag::Reject).unwrap();
        let flags: Vec<Flag> = cat.photos().unwrap().iter().map(|p| p.flag).collect();
        assert_eq!(flags, vec![Flag::Pick, Flag::Reject, Flag::Unflagged]);
    }

    #[test]
    fn marks_skip_removed_photos() {
        let (mut cat, ids) = catalog_with(2);
        cat.remove(ids[0]).unwrap();
        cat.set_rating(&ids, 3).unwrap();
        assert_eq!(cat.photo(ids[1]).unwrap().rating, 3);
    }

    #[test]
    fn unknown_flag_values_read_as_unflagged() {
        assert_eq!(Flag::from_db(7), Flag::Unflagged);
        for f in [Flag::Unflagged, Flag::Pick, Flag::Reject] {
            assert_eq!(Flag::from_db(f.to_db()), f);
        }
    }
}
