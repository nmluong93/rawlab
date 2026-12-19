//! The Library grid's sort order: up to three fields, each ascending or descending, so photos
//! can be ordered by rating, then capture time, then name.

use std::cmp::Ordering;

use rawlab_core::{CatalogPhoto, ColorLabel, Flag};
use serde::{Deserialize, Serialize};

/// The most fields one order uses.
pub const MAX_SORT_KEYS: usize = 3;

/// A field the grid can be sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    CaptureTime,
    FileName,
    Rating,
    Flag,
    Label,
    Camera,
}

impl SortField {
    /// Every field, in menu order.
    pub const ALL: [SortField; 6] = [
        SortField::CaptureTime,
        SortField::FileName,
        SortField::Rating,
        SortField::Flag,
        SortField::Label,
        SortField::Camera,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SortField::CaptureTime => "Capture time",
            SortField::FileName => "File name",
            SortField::Rating => "Rating",
            SortField::Flag => "Flag",
            SortField::Label => "Color label",
            SortField::Camera => "Camera",
        }
    }

    /// Whether a mark changes where photos sort by this field.
    fn follows_marks(self) -> bool {
        matches!(self, SortField::Rating | SortField::Flag | SortField::Label)
    }

    /// Ascending order of two photos by this field. A photo with no value (no capture time,
    /// no camera) is "missing" and handled by [`SortKey::compare`].
    fn compare(self, a: &CatalogPhoto, b: &CatalogPhoto) -> Option<Ordering> {
        let flag_rank = |f: Flag| match f {
            Flag::Reject => 0,
            Flag::Unflagged => 1,
            Flag::Pick => 2,
        };
        let label_rank = |l: ColorLabel| {
            ColorLabel::LABELS
                .iter()
                .position(|&x| x == l)
                .unwrap_or(ColorLabel::LABELS.len())
        };
        Some(match self {
            SortField::CaptureTime => a.captured.as_ref()?.cmp(b.captured.as_ref()?),
            SortField::FileName => natural(&a.file_name, &b.file_name),
            SortField::Rating => a.rating.cmp(&b.rating),
            SortField::Flag => flag_rank(a.flag).cmp(&flag_rank(b.flag)),
            SortField::Label => label_rank(a.label).cmp(&label_rank(b.label)),
            SortField::Camera => natural(a.camera.as_ref()?, b.camera.as_ref()?),
        })
    }

    fn has_value(self, p: &CatalogPhoto) -> bool {
        match self {
            SortField::CaptureTime => p.captured.is_some(),
            SortField::Camera => p.camera.is_some(),
            _ => true,
        }
    }
}

/// One field of an order and its direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortKey {
    pub field: SortField,
    pub descending: bool,
}

impl SortKey {
    pub fn new(field: SortField, descending: bool) -> Self {
        Self { field, descending }
    }

    /// Photos without a value (no capture time, no camera) come last in either direction, as
    /// they do in the catalog. No stars and no label are values: the lowest ones.
    fn compare(self, a: &CatalogPhoto, b: &CatalogPhoto) -> Ordering {
        match (self.field.has_value(a), self.field.has_value(b)) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Ordering::Equal,
            (true, true) => {
                let o = self.field.compare(a, b).unwrap_or(Ordering::Equal);
                if self.descending { o.reverse() } else { o }
            }
        }
    }
}

/// The grid's order: its keys in turn, then file name and catalog id so it never wobbles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarySort {
    pub keys: Vec<SortKey>,
}

impl Default for LibrarySort {
    /// The catalog's own order: capture time, then file name.
    fn default() -> Self {
        Self {
            keys: vec![SortKey::new(SortField::CaptureTime, false)],
        }
    }
}

impl LibrarySort {
    /// The order with at most [`MAX_SORT_KEYS`] keys, each field once, and at least one key.
    pub fn cleaned(mut self) -> Self {
        let mut seen = Vec::new();
        self.keys.retain(|k| {
            let new = !seen.contains(&k.field);
            seen.push(k.field);
            new
        });
        self.keys.truncate(MAX_SORT_KEYS);
        if self.keys.is_empty() {
            return Self::default();
        }
        self
    }

    fn compare(&self, a: &CatalogPhoto, b: &CatalogPhoto) -> Ordering {
        self.keys
            .iter()
            .map(|k| k.compare(a, b))
            .find(|o| o.is_ne())
            .unwrap_or_else(|| natural(&a.file_name, &b.file_name).then(a.id.cmp(&b.id)))
    }

    pub(super) fn sort(&self, photos: &mut [CatalogPhoto]) {
        photos.sort_by(|a, b| self.compare(a, b));
    }

    /// Whether setting a mark can move photos in this order.
    pub(super) fn follows_marks(&self) -> bool {
        self.keys.iter().any(|k| k.field.follows_marks())
    }
}

fn trim_zeros(s: &[u8]) -> &[u8] {
    let z = s.iter().take_while(|&&c| c == b'0').count();
    &s[z..]
}

/// Text order that ignores case and reads digit runs as numbers (`DSC9` before `DSC10`).
/// Compares in place, without allocating: it runs for every pair a sort compares.
fn natural(a: &str, b: &str) -> Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    let digits_end =
        |s: &[u8], from: usize| from + s[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let (ie, je) = (digits_end(x, i), digits_end(y, j));
            let (n, m) = (trim_zeros(&x[i..ie]), trim_zeros(&y[j..je]));
            let o = n.len().cmp(&m.len()).then_with(|| n.cmp(m));
            if o.is_ne() {
                return o;
            }
            (i, j) = (ie, je);
            continue;
        }
        // Whole characters, so a multi-byte letter compares by its lowercase form.
        let c = a[i..].chars().next().unwrap_or_default();
        let d = b[j..].chars().next().unwrap_or_default();
        let o = c.to_lowercase().cmp(d.to_lowercase());
        if o.is_ne() {
            return o;
        }
        (i, j) = (i + c.len_utf8(), j + d.len_utf8());
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::PhotoId;

    use super::*;

    fn photo(id: i64, name: &str, captured: Option<&str>, rating: u8) -> CatalogPhoto {
        CatalogPhoto {
            id: PhotoId(id),
            path: PathBuf::from(format!("/p/{name}")),
            file_name: name.into(),
            camera: None,
            lens: None,
            captured: captured.map(str::to_string),
            edited: false,
            has_thumbnail: false,
            rating,
            flag: Flag::Unflagged,
            label: ColorLabel::None,
            keywords: Vec::new(),
            collections: Vec::new(),
            copy: None,
        }
    }

    fn ids(photos: &[CatalogPhoto]) -> Vec<i64> {
        photos.iter().map(|p| p.id.0).collect()
    }

    fn sample() -> Vec<CatalogPhoto> {
        vec![
            photo(1, "DSC10.ARW", Some("2024:06:15 10:00:00"), 3),
            photo(2, "DSC9.ARW", Some("2024:06:15 09:00:00"), 5),
            photo(3, "dsc11.ARW", None, 3),
            photo(4, "DSC8.ARW", Some("2024:06:14 12:00:00"), 3),
        ]
    }

    #[test]
    fn the_default_is_capture_time_with_undated_last() {
        let mut p = sample();
        LibrarySort::default().sort(&mut p);
        assert_eq!(ids(&p), [4, 2, 1, 3]);
        let newest = LibrarySort {
            keys: vec![SortKey::new(SortField::CaptureTime, true)],
        };
        newest.sort(&mut p);
        assert_eq!(ids(&p), [1, 2, 4, 3], "undated stays last when reversed");
    }

    #[test]
    fn keys_apply_in_turn() {
        let mut p = sample();
        let by_rating_then_time = LibrarySort {
            keys: vec![
                SortKey::new(SortField::Rating, true),
                SortKey::new(SortField::CaptureTime, false),
            ],
        };
        by_rating_then_time.sort(&mut p);
        assert_eq!(ids(&p), [2, 4, 1, 3]);
        assert!(by_rating_then_time.follows_marks());
        assert!(!LibrarySort::default().follows_marks());
    }

    #[test]
    fn names_sort_naturally_ignoring_case() {
        let mut p = sample();
        LibrarySort {
            keys: vec![SortKey::new(SortField::FileName, false)],
        }
        .sort(&mut p);
        assert_eq!(ids(&p), [4, 2, 1, 3]);
        assert_eq!(
            natural("a01", "a1"),
            "a01".cmp("a1"),
            "equal numbers fall back to the text"
        );
    }

    #[test]
    fn flags_and_labels_have_a_meaningful_order() {
        let mut p = sample();
        p[0].flag = Flag::Pick;
        p[1].flag = Flag::Reject;
        p[2].label = ColorLabel::Red;
        p[3].label = ColorLabel::Blue;
        let by = |field| LibrarySort {
            keys: vec![SortKey::new(field, false)],
        };
        let mut f = p.clone();
        by(SortField::Flag).sort(&mut f);
        assert_eq!(ids(&f), [2, 4, 3, 1], "rejects, unflagged, picks; ties by name");
        by(SortField::Label).sort(&mut p);
        assert_eq!(ids(&p), [3, 4, 2, 1], "red, blue, then unlabeled");
    }

    #[test]
    fn an_order_is_cleaned_to_three_distinct_keys() {
        let k = |f| SortKey::new(f, false);
        let s = LibrarySort {
            keys: vec![
                k(SortField::Rating),
                k(SortField::Rating),
                k(SortField::Flag),
                k(SortField::Label),
                k(SortField::Camera),
            ],
        }
        .cleaned();
        assert_eq!(
            s.keys,
            [k(SortField::Rating), k(SortField::Flag), k(SortField::Label)]
        );
        assert_eq!(LibrarySort { keys: vec![] }.cleaned(), LibrarySort::default());
    }
}
