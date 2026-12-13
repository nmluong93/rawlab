//! Lens profiles from the bundled lensfun database (CC BY-SA 3.0, see
//! `data/lensfun/LICENSE.md`), for cameras and lenses that do not store their own correction
//! data.
//!
//! - `db`: loading the converted database once.
//! - `matching`: finding the camera and the lens named in a file's EXIF.
//! - `calibration`: turning a lens's calibration into a [`super::LensProfile`].

mod calibration;
mod db;
mod matching;

pub(crate) use calibration::profile_for;
pub use db::{LENSFUN_ATTRIBUTION, lens_makers, lens_models};
pub(crate) use matching::{camera_crop_factor, find_lens};
