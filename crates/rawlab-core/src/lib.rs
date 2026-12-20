//! rawlab core: decoding, edit recipes, color math and the CPU reference pipeline.
//!
//! This crate has no GPU or UI dependencies.

pub mod auto;
pub mod camera_profile;
pub mod catalog;
pub mod color;
pub mod curve;
pub mod decode;
pub mod develop;
pub mod export;
pub mod histogram;
pub mod history;
pub mod lens;
pub mod lightroom;
pub mod local;
pub mod merge;
pub mod naming;
pub mod presets;
pub mod recipe;
pub mod sidecar;
pub mod straighten;
pub mod synthetic;
mod xml;

pub use auto::{AnalysisProxy, AutoSettings, auto_settings, auto_white_balance};
pub use catalog::{Catalog, CatalogError, CatalogPhoto, ColorLabel, Flag, MAX_RATING, PhotoId};
pub use decode::{DecodeError, Orientation, PhotoSummary, RawDecoder, RawFrame, SensorLayout, decode_file};
pub use develop::{
    DevelopParams, ViewOptions, as_shot_temp_tint, render_cpu, render_cpu_in, render_cpu_view,
};
pub use histogram::Histogram;
pub use history::{EditHistory, HistoryStep};
pub use lens::{LensProfile, PhotoLens, ProfileSource};
pub use recipe::{
    Crop, CurvePoint, EditRecipe, HslBand, LensCorrection, NoiseReduction, ProcessVersion, Profile,
    ProfileLens, RecipeError, SettingGroup, Sharpening, ToneCurve, WhiteBalance, copy_settings,
};
