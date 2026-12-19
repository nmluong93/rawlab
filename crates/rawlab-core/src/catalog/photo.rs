//! The photo row: [`PhotoId`], [`CatalogPhoto`] as the library lists it, [`NewPhoto`] as
//! import adds it, and the query columns that read one (keywords and collections included).

use std::path::PathBuf;

use super::collections::{CollectionId, split_collections};
use super::keywords::split_keywords;
use super::marks::{ColorLabel, Flag};

/// A photo's row id in the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PhotoId(pub i64);

/// One photo as the library lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogPhoto {
    pub id: PhotoId,
    /// Absolute path of the original. A photo inside the library folder is stored relative to
    /// it, so this follows the library to wherever its drive is mounted.
    pub path: PathBuf,
    pub file_name: String,
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// Capture time as the camera wrote it (`YYYY:MM:DD HH:MM:SS`).
    pub captured: Option<String>,
    /// True when the photo has edits saved (a recipe other than the default).
    pub edited: bool,
    pub has_thumbnail: bool,
    /// Star rating, 0 (none) to [`super::MAX_RATING`].
    pub rating: u8,
    pub flag: Flag,
    pub label: ColorLabel,
    /// The photo's keywords, sorted ignoring case.
    pub keywords: Vec<String>,
    /// The collections the photo is in, by id, ascending.
    pub collections: Vec<CollectionId>,
    /// For a virtual copy: the photo it copies and its name ("Copy 1"). `path` is then the
    /// original's.
    pub copy: Option<(PhotoId, String)>,
}

impl CatalogPhoto {
    /// The name to show: the file name, and for a virtual copy its copy name too.
    pub fn display_name(&self) -> String {
        match &self.copy {
            Some((_, name)) => format!("{} ({name})", self.file_name),
            None => self.file_name.clone(),
        }
    }
}

/// What import knows about a photo it adds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewPhoto {
    /// Absolute path of the original; [`super::import_files`] passes it canonicalized, so the
    /// same file is never added twice under two spellings.
    pub path: PathBuf,
    pub file_size: u64,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub captured: Option<String>,
}

/// The capture day `YYYY-MM-DD` from a capture time as cameras write it
/// (`YYYY:MM:DD HH:MM:SS`), or `None` when it is not a real date (a camera with no clock set
/// writes `0000:00:00 00:00:00`).
pub(crate) fn capture_day(captured: &str) -> Option<String> {
    let parts: Vec<&str> = captured.get(..10)?.split(':').collect();
    let ok = parts.len() == 3
        && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
        && parts.iter().map(|p| p.len()).eq([4, 2, 2])
        && parts[0] != "0000";
    ok.then(|| parts.join("-"))
}

/// The start of a photo query: every column [`photo_from_row`] reads, from `photos p`. Its
/// last columns list the photo's keyword names (see `keywords.rs`) and collection ids, and
/// what a virtual copy copies. A virtual copy reads its original's path (`m`).
pub(super) const PHOTO_SELECT: &str = "SELECT p.id, COALESCE(m.path, p.path), p.file_name, p.camera, p.lens, \
     p.captured_at, p.recipe IS NOT NULL, \
     EXISTS (SELECT 1 FROM thumbnails t WHERE t.photo_id = p.id), p.rating, p.flag, p.label, \
     (SELECT group_concat(k.name, char(31)) \
      FROM photo_keywords pk JOIN keywords k ON k.id = pk.keyword_id WHERE pk.photo_id = p.id), \
     (SELECT group_concat(cp.collection_id) \
      FROM collection_photos cp WHERE cp.photo_id = p.id), \
     p.copy_of, p.copy_name \
     FROM photos p LEFT JOIN photos m ON m.id = p.copy_of";

/// A photo read from a row of [`PHOTO_SELECT`], with its path as stored.
pub(super) fn photo_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CatalogPhoto> {
    Ok(CatalogPhoto {
        id: PhotoId(r.get(0)?),
        path: PathBuf::from(r.get::<_, String>(1)?),
        file_name: r.get(2)?,
        camera: r.get(3)?,
        lens: r.get(4)?,
        captured: r.get(5)?,
        edited: r.get(6)?,
        has_thumbnail: r.get(7)?,
        rating: r.get::<_, i64>(8)?.clamp(0, super::MAX_RATING as i64) as u8,
        flag: Flag::from_db(r.get(9)?),
        label: ColorLabel::from_db(r.get(10)?),
        keywords: split_keywords(r.get::<_, Option<String>>(11)?),
        collections: split_collections(r.get::<_, Option<String>>(12)?),
        copy: match r.get::<_, Option<i64>>(13)? {
            Some(of) => Some((PhotoId(of), r.get::<_, Option<String>>(14)?.unwrap_or_default())),
            None => None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_days_are_read_and_blank_dates_are_not() {
        assert_eq!(capture_day("2024:06:15 18:30:00").as_deref(), Some("2024-06-15"));
        assert_eq!(capture_day("0000:00:00 00:00:00"), None);
        assert_eq!(capture_day("2024-06-15"), None);
        assert_eq!(capture_day("2024:6:15"), None);
        assert_eq!(capture_day(""), None);
    }
}
