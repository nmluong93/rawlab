//! Turning an [`EditRecipe`] into [`DevelopParams`], the numbers the pipeline uses directly.

use crate::color::{self, Mat3};
use crate::curve::{self, CurveLut};
use crate::decode::RawFrame;
use crate::recipe::{EditRecipe, ProcessVersion, WhiteBalance};

use super::calibration::calibration_matrix;
use super::color_adjust::{HSL_CENTERS_DEG, HSL_HUE_REACH};
use super::color_grade::GradeParams;
use super::detail::DetailParams;
use super::effects::EffectsParams;
use super::geometry::{Affine, crop_output_size, crop_to_display};
use super::lens::{LensParams, resolve_lens};
use super::local_adjust::{CLARITY_STRENGTH, TEXTURE_STRENGTH};
use super::masks::MaskParams;
use super::output::{OutputParams, OutputSpace};
use super::profile::ProfileParams;
use super::spots::SpotParams;

/// Recipe values resolved into the numbers the pipeline uses directly.
#[derive(Debug, Clone, PartialEq)]
pub struct DevelopParams {
    /// The develop math to run. Stages whose math differs between versions branch on it.
    pub process: ProcessVersion,
    /// Camera color profile: lookup table and base tone curve.
    pub profile: ProfileParams,
    /// Multipliers applied to camera RGB, scaled so the smallest is 1.
    pub wb: [f32; 3],
    /// White-balanced camera RGB to linear Rec.2020, with Calibration's primaries.
    pub cam_to_rgb: Mat3,
    /// Linear Rec.2020 to linear sRGB (display and JPEG output).
    pub rgb_to_out: Mat3,
    /// 2^exposure
    pub exposure_gain: f32,
    /// Tone sliders scaled to -1..1.
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    /// Tone curve table, used when `curve_on`.
    pub curve: CurveLut,
    pub curve_on: bool,
    /// Color mixer per band: hue shift (radians), saturation change and luminance change
    /// (each -1..1 scaled), and unused. Order of [`HSL_CENTERS_DEG`].
    pub hsl: [[f32; 4]; 8],
    /// Vibrance and saturation, -1..1.
    pub vibrance: f32,
    pub saturation: f32,
    /// Texture and Clarity: how strongly local detail (in stops) is scaled; Dehaze -1..1.
    pub texture: f32,
    pub clarity: f32,
    pub dehaze: f32,
    /// True when Texture, Clarity or Dehaze is set, or (from process version 5) Highlights or
    /// Shadows, so the guides are read.
    pub local_on: bool,
    /// True when any color mixer, vibrance or saturation value is set. When false the Oklab
    /// stage is skipped, so photos without these edits render exactly as before.
    pub color_on: bool,
    /// Color Grading wheels and Calibration's shadows tint.
    pub grade: GradeParams,
    /// Lens corrections: where each pixel reads the image, and a vignetting gain.
    pub lens: LensParams,
    /// Sharpening and noise reduction.
    pub detail: DetailParams,
    /// Post-crop vignetting and grain.
    pub effects: EffectsParams,
    /// Output 0..1 to upright-photo 0..1: crop and straighten.
    pub geometry: Affine,
    /// Full-resolution size of the cropped picture, in pixels.
    pub output_size: (u32, u32),
    /// Local adjustments.
    pub masks: MaskParams,
    pub spots: SpotParams,
    /// The output color space: sRGB for previews, the export's choice for export.
    pub output: OutputParams,
}

impl DevelopParams {
    /// True when a render reads the guide images: the local stage, or two-scale color noise
    /// reduction (process version 6), which reads the chroma guide.
    pub fn needs_guides(&self) -> bool {
        self.local_on || self.detail.color_coarse > 0.0
    }

    /// These parameters rendering into `space` (an export's color space).
    pub fn in_space(mut self, space: OutputSpace) -> Self {
        self.output = OutputParams::resolve(space);
        self.effects.luma = self.output.luma();
        self
    }

    /// Resolve `recipe` for `frame` with the develop math the recipe's process version asks for.
    pub fn resolve(frame: &RawFrame, recipe: &EditRecipe) -> Self {
        match recipe.process() {
            // V2 changes only the tone function (`tone::tone`), V3 the white balance of clipped
            // highlights (`highlights`), V4 the demosaic (`Demosaic::for_process`, applied
            // once per photo) and V5 moves Highlights and Shadows into the local stage
            // (`local_tone`), V6 adds a second scale to noise reduction (`detail`); the numbers
            // they read are resolved the same way.
            v @ (ProcessVersion::V1
            | ProcessVersion::V2
            | ProcessVersion::V3
            | ProcessVersion::V4
            | ProcessVersion::V5
            | ProcessVersion::V6) => Self::resolve_with(frame, recipe, v),
        }
    }

    fn resolve_with(frame: &RawFrame, recipe: &EditRecipe, process: ProcessVersion) -> Self {
        let r = recipe.clamped();
        let mult = match r.white_balance {
            WhiteBalance::AsShot => frame.as_shot_wb,
            WhiteBalance::Custom { temperature, tint } => {
                color::multipliers_for_temp_tint(&frame.xyz_to_cam, temperature, tint)
            }
        };
        let min = mult.iter().cloned().fold(f32::INFINITY, f32::min).max(1e-6);
        // Only a DCP profile blends by white balance; skip the as-shot solve otherwise.
        let temperature = match (&r.profile, r.white_balance) {
            (crate::recipe::Profile::Dcp { .. }, WhiteBalance::AsShot) => as_shot_temp_tint(frame).0,
            (_, WhiteBalance::Custom { temperature, .. }) => temperature,
            _ => 0.0,
        };
        let profile = ProfileParams::resolve(&r.profile, frame, temperature);
        let curve_on = !curve::is_identity(&r.tone_curve);
        Self {
            process,
            wb: mult.map(|m| m / min),
            // Calibration's primaries act on the camera's colors, so they ride in this matrix.
            cam_to_rgb: color::mul(
                &calibration_matrix(&r.calibration),
                &profile
                    .cam_to_rgb
                    .unwrap_or_else(|| color::cam_to_rec2020(&frame.xyz_to_cam)),
            ),
            rgb_to_out: color::rec2020_to_srgb(),
            exposure_gain: (r.exposure + profile.exposure_offset).exp2(),
            contrast: r.contrast / 100.0,
            highlights: r.highlights / 100.0,
            shadows: r.shadows / 100.0,
            whites: r.whites / 100.0,
            blacks: r.blacks / 100.0,
            // Most edits leave the curve alone; skip baking it on every slider change then.
            curve: if curve_on {
                curve::bake(&r.tone_curve)
            } else {
                curve::IDENTITY_LUT
            },
            curve_on,
            hsl: hsl_params(&r),
            texture: r.texture / 100.0 * TEXTURE_STRENGTH,
            clarity: r.clarity / 100.0 * CLARITY_STRENGTH,
            dehaze: r.dehaze / 100.0,
            local_on: r.texture != 0.0
                || r.clarity != 0.0
                || r.dehaze != 0.0
                || (process.local_highlights_shadows() && (r.highlights != 0.0 || r.shadows != 0.0))
                || r.masks.iter().any(|m| m.amounts.needs_guides()),
            vibrance: r.vibrance / 100.0,
            saturation: r.saturation / 100.0,
            color_on: r.vibrance != 0.0
                || r.saturation != 0.0
                || r.hsl.iter().any(|b| *b != crate::recipe::HslBand::default()),
            grade: GradeParams::resolve(&r.color_grading).with_shadows_tint(r.calibration.shadows_tint),
            lens: resolve_lens(frame, &r.lens),
            detail: DetailParams::resolve(
                &r.sharpening,
                &r.noise_reduction,
                process.two_scale_noise_reduction(),
            ),
            effects: EffectsParams::resolve(&r.effects, &r.crop, frame.display_size()),
            geometry: crop_to_display(&r.crop, frame.display_size()),
            output_size: crop_output_size(&r.crop, frame.display_size()),
            masks: MaskParams::resolve(&r.masks, frame.display_size()),
            spots: SpotParams::resolve(&r.spots, frame.display_size()),
            output: OutputParams::default(),
            profile,
        }
    }
}

fn hsl_params(r: &EditRecipe) -> [[f32; 4]; 8] {
    let c = HSL_CENTERS_DEG;
    std::array::from_fn(|i| {
        let b = r.hsl[i];
        let next = if i == 7 { c[0] + 360.0 } else { c[i + 1] };
        let prev = if i == 0 { c[7] - 360.0 } else { c[i - 1] };
        let gap = if b.hue >= 0.0 { next - c[i] } else { c[i] - prev };
        [
            (b.hue / 100.0 * gap * HSL_HUE_REACH).to_radians(),
            b.saturation / 100.0,
            b.luminance / 100.0,
            0.0,
        ]
    })
}

/// As-shot white balance expressed as temperature and tint, for the UI.
pub fn as_shot_temp_tint(frame: &RawFrame) -> (f32, f32) {
    color::temp_tint_from_multipliers(&frame.xyz_to_cam, frame.as_shot_wb)
}
