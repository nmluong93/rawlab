//! RAW decoding behind the [`RawDecoder`] trait.
//!
//! Step 1 ships the pure-Rust `rawler` backend, which needs no system libraries on macOS.
//! A LibRaw backend can be added later without changing callers.
//!
//! - `decoder`: [`RawDecoder`], [`DecodeError`], RAW extensions, the default backend.
//! - `frame`: [`RawFrame`] and [`Orientation`].
//! - `sensor`: the backend-neutral step from sensor data to a [`RawFrame`].
//! - `rawler_backend`: the `rawler` backend.

mod decoder;
mod frame;
mod rawler_backend;
mod sensor;

pub use decoder::{DecodeError, RAW_EXTENSIONS, RawDecoder, decode_file, default_decoder, is_raw_path};
pub use frame::{Orientation, RawFrame};
pub use rawler_backend::RawlerDecoder;
pub(crate) use sensor::{Samples, SensorImage, build_frame};

#[cfg(test)]
mod tests;
