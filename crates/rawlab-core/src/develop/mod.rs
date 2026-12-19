//! Develop math and the CPU reference pipeline.
//!
//! The GPU shaders in `rawlab-gpu` implement exactly the same steps. The CPU version is the
//! specification: it is used in tests and as a fallback, and GPU output must match it.
//!
//! One module per stage, in pipeline order, each matching a block of `develop.wgsl`: `params`
//! (recipe to numbers, dispatched on process version), `demosaic` (bilinear or
//! gradient-corrected, per process version), `highlights` (white balance and clipped-highlight
//! reconstruction), `detail` (noise reduction and sharpening), `spots` (spot removal, healed or
//! cloned from another part of the photo), `lens` (distortion, chromatic aberration and
//! vignetting), `local_tone` (local Highlights and Shadows, process version 5), `local_adjust`
//! (Texture, Clarity, Dehaze), `masks` (local adjustments), `profile` (camera color profile:
//! lookup table before exposure, base curve after `tone`), `tone`, `color_adjust`,
//! `color_grade` (Color Grading wheels and the shadows tint), `calibration` (the primaries,
//! folded into the color matrix), `effects` (post-crop vignetting and grain, after the clamp),
//! `output` (the export's color space: matrix from sRGB and transfer curve),
//! `geometry` (crop, straighten and the zoomed window), `view` (preview-only options: window,
//! clipping overlay), `white_balance` (presets and the eyedropper), and `pixel` (the chain for
//! one pixel and the full CPU render).

mod calibration;
mod color_adjust;
mod color_grade;
mod demosaic;
mod detail;
mod effects;
pub mod geometry;
mod highlights;
mod lens;
mod local_adjust;
mod local_tone;
mod masks;
mod output;
mod params;
mod pixel;
mod profile;
mod spots;
mod tone;
mod view;
mod white_balance;

pub use calibration::{PRIMARY_HUE_REACH, PRIMARY_SATURATION, calibration_matrix};
pub use color_adjust::{HSL_CENTERS_DEG, adjust_color, hsl_weights, sin_cos_small};
pub use color_grade::{GRADE_CHROMA, GRADE_LUMINANCE, GradeParams, apply_grade, grade_weights};
pub use demosaic::{
    Demosaic, demosaic, demosaic_bilinear, demosaic_gains, demosaic_gradient_corrected, round_to_f16,
};
pub use detail::{DetailParams, apply_detail};
pub use effects::{EffectsParams, apply_effects, grain_noise, value_noise, vignette_distance};
pub(crate) use lens::lens_map;
pub use lens::{LENS_TABLE, LensParams};
pub use local_adjust::apply_local;
pub use local_tone::apply_local_tone;
pub(crate) use local_tone::tone_for_histogram;
pub use masks::{MASK_ROWS, MaskParams, MaskSum, apply_masks, mask_weight, range_weight};
pub use output::{ADOBE_RGB_GAMMA, OutputParams, OutputSpace};
pub use params::{DevelopParams, as_shot_temp_tint};
pub use pixel::{Rgb8Image, develop_pixel, develop_pixel_local, render_cpu, render_cpu_in, render_cpu_view};
pub(crate) use pixel::{luma, working_rgb};
pub use profile::{
    BaseCurve, PROFILE_MAX_ENTRIES, ProfileParams, ProfileTable, apply_base_curve, apply_profile_look,
    apply_profile_table, calibration_weight, find_dcp, hsv_to_rgb, rgb_to_hsv,
};
pub use spots::{HEAL_RATIO_LIMIT, RING_POINTS, RING_SCALE, SpotParams, ring_point, spot_weight};
pub(crate) use tone::TONE_GAMMA;
pub use tone::{tone, tone_v1, tone_v2, tone_v5};
pub use view::{SHADOW_CLIP_LEVEL, ViewOptions, clip_overlay, highlight_clip_level};
pub use white_balance::{
    EYEDROPPER_HALF, WbPreset, neutral_temp_tint, picture_to_source, sample_block, sample_rect,
};

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn bell(x: f32, center: f32, width: f32) -> f32 {
    let d = (x - center) / width;
    (-d * d).exp()
}

#[cfg(test)]
mod tests;
