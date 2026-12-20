//! The photo catalog: one SQLite file that lists imported photos by the path of their
//! original, with each photo's edit recipe and a small thumbnail. It lives in a library
//! folder, which can sit on any drive. Originals are only read.
//!
//! - `store`: [`Catalog`], its errors and row types.
//! - `backup`: catalog backups in the library's `Backups` folder, on a schedule.
//! - `schema`: the table layout and its migrations.
//! - `copy`: copy import from a card into the library's dated folders, verified.
//! - `sources`: camera cards among the mounted drives.
//! - `photo`: the photo row types and the query that reads them.
//! - `collections`: collections, sets of photos gathered by hand or picked by rules.
//! - `smart`: smart collection rules and matching a photo against them.
//! - `history`: each photo's edit history and snapshots.
//! - `keywords`: keywords and the photos that carry them.
//! - `marks`: star ratings, pick/reject flags and color labels.
//! - `import`: finding RAW files and adding them to a catalog.
//! - `library`: the library folder (catalog file and copied photos) and finding it again.
//! - `paths`: photo paths stored relative to the library folder.
//! - `lock`: the lock file that keeps two computers from opening one library at once.
//! - `virtual_copy`: virtual copies, a second version of a photo from the same original.
//! - `thumbnail`: making, encoding and decoding the stored thumbnails.

mod backup;
mod collections;
mod copy;
mod history;
mod import;
mod keywords;
mod library;
mod lock;
mod marks;
mod paths;
mod photo;
mod schema;
mod smart;
mod sources;
mod store;
mod thumbnail;
mod virtual_copy;

pub use backup::{
    BACKUPS_FOLDER_NAME, BackupSchedule, KEEP_BACKUPS, backup_due, backups_folder, last_backup, list_backups,
};
pub use collections::{Collection, CollectionId, CollectionKind};
pub use copy::{
    CardPhoto, CopyProgress, CopyReport, CopyTarget, copy_photos, copy_verified, date_folder, day_of,
    free_name, scan_card,
};
pub use history::{Snapshot, SnapshotId};
pub use import::{ImportReport, collect_raw_files, import_files, import_files_while};
pub(crate) use import::{PhotoShape, ReadPhoto, in_import_pool, read_photo_shaped};
pub(crate) use keywords::clean_keyword;
pub use keywords::{MAX_KEYWORD_LEN, keyword_key, parse_keywords};
pub use library::{
    CATALOG_FILE_NAME, LIBRARY_FOLDER_NAME, PHOTOS_FOLDER_NAME, catalog_file, create_library, find_library,
    is_library, mounted_volumes, open_library,
};
pub use lock::{
    LOCK_REFRESH_SECS, LOCK_RETRY_SECS, LOCK_STALE_SECS, LibraryLock, LockError, LockOwner, LockRefresher,
};
pub use marks::{ColorLabel, Flag, MAX_RATING};
pub use photo::{CatalogPhoto, NewPhoto, PhotoId};
pub use smart::{Compare, Matching, Rule, SmartMatcher, SmartRules, TextMatch};
pub use sources::{CAMERA_FOLDER, card_volumes, is_card};
pub use store::{Catalog, CatalogError};
pub use thumbnail::{
    THUMBNAIL_SIDE, Thumbnail, decode_thumbnail, encode_thumbnail, preview_thumbnail, thumbnail_size,
};

#[cfg(test)]
mod tests;
