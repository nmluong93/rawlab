//! User presets, one JSON file each in a folder next to the catalog.
//!
//! - `store`: saving, listing and deleting preset files of any kind.
//! - `develop`: Develop presets (groups of settings).
//! - `export`: export presets (JPEG settings, folder, file naming).

mod develop;
mod export;
mod store;

pub use develop::{PRESETS_DIR, Preset};
pub use export::{EXPORT_PRESETS_DIR, ExportFolder, ExportOptions, ExportPreset};
pub use store::{NamedPreset, PresetError, delete_preset, load_presets, preset_file_name, save_preset};
