//! rawlab core: decoding, edit recipes, color math and the CPU reference pipeline.
//!
//! This crate has no GPU or UI dependencies.

pub mod auto;
pub mod catalog;
pub mod color;
pub mod curve;
pub mod decode;
pub mod develop;
pub mod export;
pub mod lens;
pub mod local;
pub mod recipe;
pub mod synthetic;

pub use auto::{AnalysisProxy, AutoSettings, auto_settings, auto_white_balance};
pub use catalog::{Catalog, CatalogError, CatalogPhoto, PhotoId};
pub use decode::{DecodeError, Orientation, PhotoSummary, RawDecoder, RawFrame, decode_file};
pub use develop::{DevelopParams, as_shot_temp_tint, render_cpu};
pub use lens::{LensProfile, PhotoLens, ProfileSource};
pub use recipe::{
    CurvePoint, EditRecipe, HslBand, LensCorrection, ProcessVersion, ProfileLens, RecipeError, ToneCurve,
    WhiteBalance,
};
