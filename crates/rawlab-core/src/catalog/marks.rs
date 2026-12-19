//! Star ratings, pick/reject flags and color labels: the marks a photographer sets while
//! culling.

use rusqlite::params;

use super::{Catalog, CatalogError, PhotoId};

/// The highest star rating.
pub const MAX_RATING: u8 = 5;

/// A photo's pick flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// A photo's color label. The names and keys (6 to 9; purple has no key) match the ones
/// photographers know from other editors, so an imported label keeps its meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorLabel {
    #[default]
    None,
    Red,
    Yellow,
    Green,
    Blue,
    Purple,
}

impl ColorLabel {
    /// The labels a photo can carry, in menu order.
    pub const LABELS: [ColorLabel; 5] = [
        ColorLabel::Red,
        ColorLabel::Yellow,
        ColorLabel::Green,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ];

    /// The label's name, as menus and status lines show it.
    pub fn name(self) -> &'static str {
        match self {
            ColorLabel::None => "None",
            ColorLabel::Red => "Red",
            ColorLabel::Yellow => "Yellow",
            ColorLabel::Green => "Green",
            ColorLabel::Blue => "Blue",
            ColorLabel::Purple => "Purple",
        }
    }

    /// The value stored in the `label` column.
    fn to_db(self) -> i64 {
        match self {
            ColorLabel::None => 0,
            ColorLabel::Red => 1,
            ColorLabel::Yellow => 2,
            ColorLabel::Green => 3,
            ColorLabel::Blue => 4,
            ColorLabel::Purple => 5,
        }
    }

    /// Read the `label` column; an unknown value counts as no label.
    pub(super) fn from_db(v: i64) -> Self {
        match v {
            1 => ColorLabel::Red,
            2 => ColorLabel::Yellow,
            3 => ColorLabel::Green,
            4 => ColorLabel::Blue,
            5 => ColorLabel::Purple,
            _ => ColorLabel::None,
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

    /// Set the color label of every photo in `ids`, in one transaction.
    pub fn set_label(&mut self, ids: &[PhotoId], label: ColorLabel) -> Result<(), CatalogError> {
        self.update_each(ids, "UPDATE photos SET label = ?1 WHERE id = ?2", label.to_db())
    }

    fn update_each(&mut self, ids: &[PhotoId], sql: &str, value: i64) -> Result<(), CatalogError> {
        let tx = self.conn.savepoint()?;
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
        assert_eq!(
            (p.rating, p.flag, p.label),
            (0, Flag::Unflagged, ColorLabel::None)
        );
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
    fn labels_round_trip_through_the_catalog() {
        let (mut cat, ids) = catalog_with(3);
        cat.set_label(&ids[..2], ColorLabel::Green).unwrap();
        cat.set_label(&ids[1..2], ColorLabel::Purple).unwrap();
        let labels: Vec<ColorLabel> = cat.photos().unwrap().iter().map(|p| p.label).collect();
        assert_eq!(
            labels,
            vec![ColorLabel::Green, ColorLabel::Purple, ColorLabel::None]
        );
        cat.set_label(&ids[..1], ColorLabel::None).unwrap();
        assert_eq!(cat.photo(ids[0]).unwrap().label, ColorLabel::None);
    }

    #[test]
    fn unknown_label_values_read_as_no_label() {
        assert_eq!(ColorLabel::from_db(42), ColorLabel::None);
        for l in std::iter::once(ColorLabel::None).chain(ColorLabel::LABELS) {
            assert_eq!(ColorLabel::from_db(l.to_db()), l);
        }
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
