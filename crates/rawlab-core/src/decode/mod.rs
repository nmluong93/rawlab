//! RAW decoding behind the [`RawDecoder`] trait.
//!
//! Step 1 ships the pure-Rust `rawler` backend, which needs no system libraries on macOS.
//! A LibRaw backend can be added later without changing callers.
//!
//! - `decoder`: [`RawDecoder`], [`DecodeError`], RAW extensions, the default backend.
//! - `frame`: [`RawFrame`] and [`Orientation`].
//! - `metadata`: [`PhotoMetadata`], how a photo was taken, copied into exported files.
//! - `summary`: [`PhotoSummary`], the cheap read used at import (metadata and embedded preview).
//! - `sensor`: the backend-neutral step from sensor data to a [`RawFrame`].
//! - `xtrans`: interpolation of Fujifilm X-Trans sensors to RGB at decode.
//! - `rawler_backend`: the `rawler` backend.

mod decoder;
mod frame;
mod metadata;
mod rawler_backend;
mod sensor;
mod summary;
mod xtrans;

pub use decoder::{DecodeError, RAW_EXTENSIONS, RawDecoder, decode_file, default_decoder, is_raw_path};
pub use frame::{Orientation, RawFrame, SensorLayout};
pub use metadata::{PhotoMetadata, Ratio};
pub use rawler_backend::RawlerDecoder;
use sensor::Mosaic;
pub(crate) use sensor::{Samples, SensorImage, build_frame};
pub use summary::{PhotoSummary, PreviewImage};

#[cfg(test)]
mod tests;
