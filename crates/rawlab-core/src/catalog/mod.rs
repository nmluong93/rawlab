//! The photo catalog: one SQLite file that lists imported photos by the path of their
//! original, with each photo's edit recipe and a small thumbnail. It lives in a library
//! folder, which can sit on any drive. Originals are only read.
//!
//! - `store`: [`Catalog`], its errors and row types.
//! - `schema`: the table layout and its migrations.
//! - `import`: finding RAW files and adding them to a catalog.
//! - `library`: the library folder (catalog file and copied photos) and finding it again.
//! - `paths`: photo paths stored relative to the library folder.
//! - `lock`: the lock file that keeps two computers from opening one library at once.
//! - `thumbnail`: making, encoding and decoding the stored thumbnails.

mod import;
mod library;
mod lock;
mod paths;
mod schema;
mod store;
mod thumbnail;

pub use import::{ImportReport, collect_raw_files, import_files};
pub use library::{
    CATALOG_FILE_NAME, LIBRARY_FOLDER_NAME, PHOTOS_FOLDER_NAME, catalog_file, create_library, find_library,
    is_library, mounted_volumes, open_library,
};
pub use lock::{LOCK_REFRESH_SECS, LOCK_STALE_SECS, LibraryLock, LockError, LockOwner, LockRefresher};
pub use store::{Catalog, CatalogError, CatalogPhoto, NewPhoto, PhotoId};
pub use thumbnail::{
    THUMBNAIL_SIDE, Thumbnail, decode_thumbnail, encode_thumbnail, preview_thumbnail, thumbnail_size,
};

#[cfg(test)]
mod tests;
