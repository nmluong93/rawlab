//! The non-destructive edit recipe: every adjustment the user makes to one photo.
//!
//! - `version`: process versions (which develop math a recipe asks for).
//! - `panels`: white balance, tone curve, color mixer and lens corrections.
//! - `profile`: the camera color profile.
//! - `grading`: Color Grading wheels.
//! - `calibration`: the Calibration panel (shadows tint, primaries).
//! - `effects`: post-crop vignetting and grain.
//! - `crop`: crop rectangle and straighten angle.
//! - `detail`: sharpening and noise reduction.
//! - `masks`: local adjustments (linear, radial, brush) and their settings.
//! - `spots`: spot removal (heal and clone circles).
//! - `groups`: groups of settings for Copy / Paste, Sync and presets.
//! - `edit`: [`EditRecipe`] itself, slider limits, clamping and JSON.

mod calibration;
mod crop;
mod detail;
mod edit;
mod effects;
mod grading;
mod groups;
mod masks;
mod panels;
mod profile;
mod spots;
mod version;

pub use calibration::Calibration;
pub use crop::{Crop, MIN_CROP_SIDE};
pub use detail::{NoiseReduction, Sharpening};
pub use edit::{EditRecipe, RecipeError, limits};
pub use effects::Effects;
pub use grading::{ColorGrading, GradeWheel, grade_limits};
pub use groups::{SettingGroup, copy_settings};
pub use masks::{
    AiTarget, COVERAGE_PER_SLOT, Coverage, Dab, LocalAmounts, MAX_COVERAGE_SIDE, MAX_DABS, MAX_MASKS, Mask,
    MaskRange, MaskRefine, MaskShape, clamp_masks, mask_limits,
};
pub use panels::{CurvePoint, HSL_BANDS, HslBand, LensCorrection, ProfileLens, ToneCurve, WhiteBalance};
pub use profile::Profile;
pub use spots::{MAX_SPOTS, Spot, SpotMode, clamp_spots, spot_limits};
pub use version::{CURRENT_PROCESS_VERSION, ProcessVersion};

/// `v` clamped to `range`, or `neutral` when `v` is NaN or infinite (`f32::clamp` would pass
/// NaN through to the render).
pub(crate) fn clamp_or(v: f32, range: (f32, f32), neutral: f32) -> f32 {
    if v.is_finite() {
        v.clamp(range.0, range.1)
    } else {
        neutral
    }
}

#[cfg(test)]
mod tests;
