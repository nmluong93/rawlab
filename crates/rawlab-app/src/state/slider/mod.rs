//! The Develop panel's controls: which sliders exist, their labels, ranges and defaults, and
//! which recipe field each one edits (`fields`, the single mapping table).

mod channels;
mod controls;
mod fields;
mod params;

pub use channels::{CurveChannel, GradeRange, HslChannel};
pub use controls::Slider;
#[cfg(test)]
pub(super) use params::{CalibrationParam, CurveParam, DetailParam, EffectParam, LensParam};

/// True when a slider widget reporting `shown` only snapped `current` to its `step` or into
/// its `range` while drawing, without the user moving it. egui's slider rounds a value that is
/// off its step grid (an as-shot white balance, an Auto result) the first time it draws it and
/// reports that as a change; taking it as an edit would mark every photo edited on opening.
/// A real move is at least one step away, so anything within half a step is a snap.
pub fn is_widget_snap(current: f32, shown: f32, step: f32, range: (f32, f32)) -> bool {
    let current = current.clamp(range.0, range.1);
    (shown - current).abs() <= step * 0.5 * (1.0 + 1e-3)
}
