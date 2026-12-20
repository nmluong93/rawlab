//! Import from Lightroom: its Develop settings as key and value, read from preset files and
//! catalogs and mapped slider by slider onto an [`EditRecipe`](crate::EditRecipe).
//!
//! - `settings`: the settings as read, before mapping ([`LrSettings`]).
//! - `xmp`: a small XML reader for `.xmp` presets (the `crs:` Camera Raw keys).
//! - `lua`: a small reader for the Lua tables of `.lrtemplate` presets and the catalog.
//! - `mapping`: Lightroom keys to recipe fields and setting groups.
//! - `crop`: a Lightroom crop (on the stored image) to a rawlab crop (on the upright photo).
//! - `preset`: reading a preset file into a rawlab [`Preset`](crate::presets::Preset).
//! - `catalog`: reading a `.lrcat` catalog, through a copy.
//! - `import`: adding a catalog's photos, marks and edits to a rawlab catalog.
//! - `error`: why a file could not be read.
//!
//! Nothing here writes to a Lightroom file: files are only read.

mod catalog;
mod crop;
mod error;
mod import;
mod lua;
mod mapping;
mod preset;
mod settings;
mod xmp;

pub use catalog::{LrCatalog, LrPhoto, read_catalog};
pub use error::LightroomError;
pub use import::{CatalogImport, import_catalog};
pub(crate) use mapping::map_settings;
pub use preset::{ImportedPreset, PRESET_EXTENSIONS, read_preset, read_preset_text};
pub use settings::{LrSettings, LrValue};
pub(crate) use xmp::decode_entities;
