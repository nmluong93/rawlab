//! [`EditRecipe`]: every Develop setting of one photo, its limits, clamping and JSON form.

use serde::{Deserialize, Serialize};

use super::masks::{Mask, clamp_masks};
use super::spots::{Spot, clamp_spots};
use super::{
    CURRENT_PROCESS_VERSION, Calibration, ColorGrading, Crop, CurvePoint, Effects, HslBand, LensCorrection,
    NoiseReduction, ProcessVersion, Profile, Sharpening, ToneCurve, WhiteBalance, clamp_or,
};

/// All Develop settings for one photo. Ranges match the familiar Lightroom sliders so
/// presets and catalogs map one to one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditRecipe {
    pub process_version: u32,
    /// Camera color profile. A stored recipe from before profiles reads as the camera matrix.
    #[serde(default = "Profile::legacy")]
    pub profile: Profile,
    pub white_balance: WhiteBalance,
    /// Exposure in stops, -5..+5.
    pub exposure: f32,
    /// -100..+100
    pub contrast: f32,
    /// -100..+100
    pub highlights: f32,
    /// -100..+100
    pub shadows: f32,
    /// -100..+100
    pub whites: f32,
    /// -100..+100
    pub blacks: f32,
    /// Presence: -100..+100 each.
    pub texture: f32,
    pub clarity: f32,
    pub dehaze: f32,
    /// -100..+100
    pub vibrance: f32,
    /// -100..+100
    pub saturation: f32,
    /// Color mixer, one entry per range in [`super::HSL_BANDS`] order.
    pub hsl: [HslBand; 8],
    /// Color Grading wheels.
    pub color_grading: ColorGrading,
    /// Calibration: shadows tint and the camera primaries.
    pub calibration: Calibration,
    /// Post-crop vignetting and grain.
    pub effects: Effects,
    pub tone_curve: ToneCurve,
    pub lens: LensCorrection,
    /// Detail panel.
    pub sharpening: Sharpening,
    pub noise_reduction: NoiseReduction,
    /// Crop & Straighten.
    pub crop: Crop,
    /// Local adjustments, applied in order on top of the global settings.
    pub masks: Vec<Mask>,
    /// Spot removal, applied in order before every other adjustment.
    pub spots: Vec<Spot>,
}

impl Default for EditRecipe {
    fn default() -> Self {
        Self {
            process_version: CURRENT_PROCESS_VERSION,
            profile: Profile::default(),
            white_balance: WhiteBalance::AsShot,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            whites: 0.0,
            blacks: 0.0,
            texture: 0.0,
            clarity: 0.0,
            dehaze: 0.0,
            vibrance: 0.0,
            saturation: 0.0,
            hsl: [HslBand::default(); 8],
            color_grading: ColorGrading::default(),
            calibration: Calibration::default(),
            effects: Effects::default(),
            tone_curve: ToneCurve::default(),
            lens: LensCorrection::default(),
            sharpening: Sharpening::default(),
            noise_reduction: NoiseReduction::default(),
            crop: Crop::default(),
            masks: Vec::new(),
            spots: Vec::new(),
        }
    }
}

/// Slider limits, shared by the UI and by [`EditRecipe::clamped`].
pub mod limits {
    pub const EXPOSURE: (f32, f32) = (-5.0, 5.0);
    pub const TONE: (f32, f32) = (-100.0, 100.0);
    pub const TEMPERATURE: (f32, f32) = (2000.0, 50000.0);
    pub const TINT: (f32, f32) = (-150.0, 150.0);
    /// Tone curve split points, kept apart so every region has some width.
    pub const SPLIT: (f32, f32) = (5.0, 95.0);
    /// Point curve axes.
    pub const CURVE: (f32, f32) = (0.0, 255.0);
    /// Lens profile amounts (percent of the profile).
    pub const LENS_AMOUNT: (f32, f32) = (0.0, 200.0);
    /// Manual vignette midpoint.
    pub const MIDPOINT: (f32, f32) = (0.0, 100.0);
    /// Straighten angle in degrees.
    pub const ANGLE: (f32, f32) = (-45.0, 45.0);
    pub const SHARPEN_AMOUNT: (f32, f32) = (0.0, 150.0);
    pub const SHARPEN_RADIUS: (f32, f32) = (0.5, 3.0);
    /// Sliders that run 0..100.
    pub const PERCENT: (f32, f32) = (0.0, 100.0);
}

/// Why a stored recipe cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum RecipeError {
    #[error("invalid recipe JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("recipe uses process version {0}, but this build supports 1 to {CURRENT_PROCESS_VERSION}")]
    UnsupportedVersion(u32),
}

impl EditRecipe {
    /// A copy with every value inside its slider range.
    pub fn clamped(&self) -> Self {
        let t = |v: f32| clamp_or(v, limits::TONE, 0.0);
        let d = ToneCurve::default();
        Self {
            process_version: self.process_version,
            profile: self.profile.clone(),
            white_balance: match self.white_balance {
                WhiteBalance::AsShot => WhiteBalance::AsShot,
                // A non-finite custom white balance has no sensible value: use the camera's.
                WhiteBalance::Custom { temperature, tint }
                    if !temperature.is_finite() || !tint.is_finite() =>
                {
                    WhiteBalance::AsShot
                }
                WhiteBalance::Custom { temperature, tint } => WhiteBalance::Custom {
                    temperature: temperature.clamp(limits::TEMPERATURE.0, limits::TEMPERATURE.1),
                    tint: tint.clamp(limits::TINT.0, limits::TINT.1),
                },
            },
            exposure: clamp_or(self.exposure, limits::EXPOSURE, 0.0),
            contrast: t(self.contrast),
            highlights: t(self.highlights),
            shadows: t(self.shadows),
            whites: t(self.whites),
            blacks: t(self.blacks),
            texture: t(self.texture),
            clarity: t(self.clarity),
            dehaze: t(self.dehaze),
            vibrance: t(self.vibrance),
            saturation: t(self.saturation),
            hsl: self.hsl.map(|b| HslBand {
                hue: t(b.hue),
                saturation: t(b.saturation),
                luminance: t(b.luminance),
            }),
            color_grading: self.color_grading.clamped(),
            calibration: self.calibration.clamped(),
            effects: self.effects.clamped(),
            tone_curve: {
                let c = &self.tone_curve;
                let split = |v: f32, neutral: f32| clamp_or(v, limits::SPLIT, neutral);
                // A point with a non-finite coordinate is dropped.
                let pts = |p: &[CurvePoint]| {
                    p.iter()
                        .filter(|p| p.x.is_finite() && p.y.is_finite())
                        .map(|p| CurvePoint {
                            x: p.x.clamp(limits::CURVE.0, limits::CURVE.1),
                            y: p.y.clamp(limits::CURVE.0, limits::CURVE.1),
                        })
                        .collect()
                };
                ToneCurve {
                    highlights: t(c.highlights),
                    lights: t(c.lights),
                    darks: t(c.darks),
                    shadows: t(c.shadows),
                    split_shadows: split(c.split_shadows, d.split_shadows),
                    split_midtones: split(c.split_midtones, d.split_midtones),
                    split_highlights: split(c.split_highlights, d.split_highlights),
                    point: pts(&c.point),
                    red: pts(&c.red),
                    green: pts(&c.green),
                    blue: pts(&c.blue),
                }
            },
            lens: {
                let l = &self.lens;
                let d = LensCorrection::default();
                let amount = |v: f32, neutral: f32| clamp_or(v, limits::LENS_AMOUNT, neutral);
                LensCorrection {
                    profile: l.profile,
                    profile_lens: l.profile_lens.clone(),
                    profile_distortion: amount(l.profile_distortion, d.profile_distortion),
                    profile_vignetting: amount(l.profile_vignetting, d.profile_vignetting),
                    remove_ca: l.remove_ca,
                    distortion: t(l.distortion),
                    vignetting: t(l.vignetting),
                    vignette_midpoint: clamp_or(l.vignette_midpoint, limits::MIDPOINT, d.vignette_midpoint),
                }
            },
            sharpening: self.sharpening.clamped(),
            noise_reduction: self.noise_reduction.clamped(),
            crop: self.crop.clamped(),
            masks: clamp_masks(&self.masks),
            spots: clamp_spots(&self.spots),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("recipe serializes")
    }

    /// Read a stored recipe. A recipe from a newer build (a process version this build does not
    /// know) is refused rather than rendered with the wrong math.
    pub fn from_json(s: &str) -> Result<Self, RecipeError> {
        let r: Self = serde_json::from_str(s)?;
        if ProcessVersion::from_number(r.process_version).is_none() {
            return Err(RecipeError::UnsupportedVersion(r.process_version));
        }
        Ok(r)
    }

    /// The develop math to render this recipe with. Stored recipes are checked by
    /// [`EditRecipe::from_json`]; a recipe built in code with an unknown number renders with the
    /// current math.
    pub fn process(&self) -> ProcessVersion {
        ProcessVersion::from_number(self.process_version).unwrap_or(ProcessVersion::CURRENT)
    }
}
