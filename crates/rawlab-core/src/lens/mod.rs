//! Lens data for one photo: the correction profile stored in the file, and an automatic
//! estimate of lateral chromatic aberration for files without one.
//!
//! - `photo`: [`PhotoLens`], what a photo knows about its lens and which profile applies.
//! - `profile`: [`LensProfile`], radial correction curves and how to read Sony's.
//! - `sony`: finding Sony's correction tags in an ARW.
//! - `lensfun`: profiles from the bundled lensfun database.
//! - `auto_ca`: measuring red and blue fringing from the sensor data.
//!
//! How the curves become pixels is in `develop::lens`.

mod auto_ca;
mod lensfun;
mod photo;
mod profile;
mod sony;

pub use auto_ca::estimate_lateral_ca;
pub use lensfun::{LENSFUN_ATTRIBUTION, lens_makers, lens_models};
pub use photo::PhotoLens;
pub(crate) use photo::lens_name;
pub use profile::{LensProfile, ProfileSource};
pub(crate) use sony::read_sony_profile;
