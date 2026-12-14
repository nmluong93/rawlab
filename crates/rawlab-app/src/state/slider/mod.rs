//! The Develop panel's controls: which sliders exist, their labels, ranges and defaults, and
//! which recipe field each one edits.

mod channels;
mod controls;

pub use channels::{CurveChannel, HslChannel};
pub use controls::Slider;
#[cfg(test)]
pub(super) use controls::{CurveParam, DetailParam, LensParam};
