//! The photo catalog: one SQLite file that lists imported photos by the path of their
//! original, with each photo's edit recipe and a small thumbnail. Originals are only read.
//!
//! - `store`: [`Catalog`], its errors and row types.
//! - `schema`: the table layout and its migrations.
//! - `history`: each photo's edit history and snapshots.
//! - `marks`: star ratings and pick/reject flags.
//! - `import`: finding RAW files and adding them to a catalog.
//! - `thumbnail`: making, encoding and decoding the stored thumbnails.

mod history;
mod import;
mod marks;
mod schema;
mod store;
mod thumbnail;

pub use history::{Snapshot, SnapshotId};
pub use import::{ImportReport, collect_raw_files, import_files};
pub use marks::{Flag, MAX_RATING};
pub use store::{Catalog, CatalogError, CatalogPhoto, NewPhoto, PhotoId};
pub use thumbnail::{
    THUMBNAIL_SIDE, Thumbnail, decode_thumbnail, encode_thumbnail, preview_thumbnail, thumbnail_size,
};

#[cfg(test)]
mod tests;
