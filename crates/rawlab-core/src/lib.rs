//! rawlab core: decoding, edit recipes, color math and the CPU reference pipeline.
//!
//! This crate has no GPU or UI dependencies.

pub mod color;
pub mod curve;
pub mod decode;
pub mod develop;
pub mod export;
pub mod local;
pub mod recipe;
pub mod synthetic;

pub use decode::{DecodeError, Orientation, RawDecoder, RawFrame, decode_file};
pub use develop::{DevelopParams, as_shot_temp_tint, render_cpu};
pub use recipe::{CurvePoint, EditRecipe, HslBand, ProcessVersion, RecipeError, ToneCurve, WhiteBalance};
