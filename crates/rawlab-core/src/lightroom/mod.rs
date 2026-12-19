//! Import from Lightroom: its Develop settings as key and value, read from preset files and
//! mapped slider by slider onto an [`EditRecipe`](crate::EditRecipe).
//!
//! - `settings`: the settings as read, before mapping ([`LrSettings`]).
//! - `xmp`: a small XML reader for `.xmp` presets (the `crs:` Camera Raw keys).
//! - `lua`: a small reader for the Lua tables of `.lrtemplate` presets (and the catalog).
//! - `mapping`: Lightroom keys to recipe fields and setting groups.
//! - `preset`: reading a preset file into a rawlab [`Preset`](crate::presets::Preset).
//!
//! Nothing here writes to a Lightroom file: files are only read.

mod lua;
mod mapping;
mod preset;
mod settings;
mod xmp;

pub use mapping::{Mapped, map_settings};
pub use preset::{ImportedPreset, LightroomError, PRESET_EXTENSIONS, read_preset, read_preset_text};
pub use settings::{LrSettings, LrValue};
