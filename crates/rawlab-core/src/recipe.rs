//! The non-destructive edit recipe: every adjustment the user makes to one photo.

use serde::{Deserialize, Serialize};

/// Current processing math. Bump only together with a new code path for the new math;
/// recipes keep the version they were made with so their look never changes silently.
pub const CURRENT_PROCESS_VERSION: u32 = ProcessVersion::CURRENT.number();

/// The develop math a recipe asks for. Code that depends on the math matches on this enum
/// (never on the raw number), so adding a version is a compile error at every place that must
/// handle it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessVersion {
    V1,
}

impl ProcessVersion {
    /// The version new edits are made with.
    pub const CURRENT: Self = Self::V1;

    /// The version stored as `n` in a recipe, if this build knows it.
    pub const fn from_number(n: u32) -> Option<Self> {
        match n {
            1 => Some(Self::V1),
            _ => None,
        }
    }

    /// The number stored in recipes.
    pub const fn number(self) -> u32 {
        match self {
            Self::V1 => 1,
        }
    }
}

/// White balance choice.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WhiteBalance {
    /// Use the multipliers the camera stored in the file.
    #[default]
    AsShot,
    /// Explicit temperature in Kelvin (2000..50000) and tint (-150..+150).
    Custom { temperature: f32, tint: f32 },
}

/// One point of a point curve, on Lightroom's 0..255 axes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
}

fn linear_curve() -> Vec<CurvePoint> {
    vec![CurvePoint { x: 0.0, y: 0.0 }, CurvePoint { x: 255.0, y: 255.0 }]
}

/// The Tone Curve panel: a parametric curve and point curves (master and per channel).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToneCurve {
    /// Parametric region sliders, -100..+100.
    pub highlights: f32,
    pub lights: f32,
    pub darks: f32,
    pub shadows: f32,
    /// Where the regions meet, 0..100 (defaults 25, 50, 75).
    pub split_shadows: f32,
    pub split_midtones: f32,
    pub split_highlights: f32,
    /// Master point curve, applied to all channels.
    pub point: Vec<CurvePoint>,
    pub red: Vec<CurvePoint>,
    pub green: Vec<CurvePoint>,
    pub blue: Vec<CurvePoint>,
}

impl Default for ToneCurve {
    fn default() -> Self {
        Self {
            highlights: 0.0,
            lights: 0.0,
            darks: 0.0,
            shadows: 0.0,
            split_shadows: 25.0,
            split_midtones: 50.0,
            split_highlights: 75.0,
            point: linear_curve(),
            red: linear_curve(),
            green: linear_curve(),
            blue: linear_curve(),
        }
    }
}

/// The eight color ranges of the color mixer, in Lightroom's order.
pub const HSL_BANDS: [&str; 8] = [
    "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple", "Magenta",
];

/// Hue, saturation and luminance adjustments for one color range, each -100..+100.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HslBand {
    pub hue: f32,
    pub saturation: f32,
    pub luminance: f32,
}

/// A lens profile picked by hand from the bundled lensfun list, by maker and model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileLens {
    pub maker: String,
    pub model: String,
}

/// The Lens Corrections panel. Profile amounts are 0..200 (100 applies the profile as
/// measured), manual sliders -100..+100, the vignette midpoint 0..100.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensCorrection {
    /// Enable Profile Corrections: correct distortion and vignetting from a lens profile.
    pub profile: bool,
    /// The profile picked by hand; `None` uses the lens data in the file, or the lensfun
    /// profile matched to the lens named in the file.
    pub profile_lens: Option<ProfileLens>,
    pub profile_distortion: f32,
    pub profile_vignetting: f32,
    /// Remove Chromatic Aberration: line up red and blue with green (lateral color fringes).
    pub remove_ca: bool,
    /// Manual distortion; positive straightens barrel distortion, negative pincushion.
    pub distortion: f32,
    /// Manual vignetting; positive brightens the corners, negative darkens them.
    pub vignetting: f32,
    /// How far from the corners manual vignetting reaches; lower reaches further in.
    pub vignette_midpoint: f32,
}

impl Default for LensCorrection {
    fn default() -> Self {
        Self {
            profile: false,
            profile_lens: None,
            profile_distortion: 100.0,
            profile_vignetting: 100.0,
            remove_ca: false,
            distortion: 0.0,
            vignetting: 0.0,
            vignette_midpoint: 50.0,
        }
    }
}

/// All Develop settings for one photo. Ranges match the familiar Lightroom sliders so
/// presets and catalogs map one to one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditRecipe {
    pub process_version: u32,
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
    /// Color mixer, one entry per range in [`HSL_BANDS`] order.
    pub hsl: [HslBand; 8],
    pub tone_curve: ToneCurve,
    pub lens: LensCorrection,
}

impl Default for EditRecipe {
    fn default() -> Self {
        Self {
            process_version: CURRENT_PROCESS_VERSION,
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
            tone_curve: ToneCurve::default(),
            lens: LensCorrection::default(),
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
}

/// Why a stored recipe cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum RecipeError {
    #[error("invalid recipe JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("recipe uses process version {0}, but this build supports 1 to {CURRENT_PROCESS_VERSION}")]
    UnsupportedVersion(u32),
}

/// `v` clamped to `range`, or `neutral` when `v` is NaN or infinite (`f32::clamp` would pass
/// NaN through to the render).
fn clamp_or(v: f32, range: (f32, f32), neutral: f32) -> f32 {
    if v.is_finite() {
        v.clamp(range.0, range.1)
    } else {
        neutral
    }
}

impl EditRecipe {
    /// A copy with every value inside its slider range.
    pub fn clamped(&self) -> Self {
        let t = |v: f32| clamp_or(v, limits::TONE, 0.0);
        let d = ToneCurve::default();
        Self {
            process_version: self.process_version,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip() {
        let r = EditRecipe {
            exposure: 0.7,
            shadows: 35.0,
            white_balance: WhiteBalance::Custom {
                temperature: 5200.0,
                tint: 8.0,
            },
            ..Default::default()
        };
        assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    }

    #[test]
    fn missing_fields_take_defaults() {
        let r = EditRecipe::from_json(r#"{"exposure": 1.5}"#).unwrap();
        assert_eq!(r.exposure, 1.5);
        assert_eq!(r.process_version, CURRENT_PROCESS_VERSION);
        assert_eq!(r.white_balance, WhiteBalance::AsShot);
    }

    #[test]
    fn clamps_to_slider_ranges() {
        let r = EditRecipe {
            exposure: 9.0,
            contrast: -300.0,
            ..Default::default()
        }
        .clamped();
        assert_eq!(r.exposure, 5.0);
        assert_eq!(r.contrast, -100.0);
    }

    #[test]
    fn new_panels_roundtrip_and_default_when_missing() {
        let mut r = EditRecipe {
            vibrance: 30.0,
            saturation: -10.0,
            ..Default::default()
        };
        r.hsl[1] = HslBand {
            hue: -20.0,
            saturation: 15.0,
            luminance: 5.0,
        };
        r.tone_curve.lights = 25.0;
        r.tone_curve.point = vec![
            CurvePoint { x: 0.0, y: 10.0 },
            CurvePoint { x: 128.0, y: 140.0 },
            CurvePoint { x: 255.0, y: 250.0 },
        ];
        assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);

        // A step 1 recipe has none of the new fields and must load with neutral values.
        let old = EditRecipe::from_json(r#"{"process_version": 1, "exposure": 0.5}"#).unwrap();
        assert_eq!(old.hsl, [HslBand::default(); 8]);
        assert_eq!(old.tone_curve, ToneCurve::default());
        assert_eq!((old.vibrance, old.saturation), (0.0, 0.0));
    }

    #[test]
    fn process_version_numbers_round_trip() {
        assert_eq!(ProcessVersion::from_number(1), Some(ProcessVersion::V1));
        assert_eq!(ProcessVersion::CURRENT.number(), CURRENT_PROCESS_VERSION);
        assert_eq!(EditRecipe::default().process(), ProcessVersion::CURRENT);
        let future = EditRecipe {
            process_version: 99,
            ..Default::default()
        };
        assert_eq!(future.process(), ProcessVersion::CURRENT);
    }

    #[test]
    fn unknown_process_versions_are_refused() {
        for v in [0, CURRENT_PROCESS_VERSION + 1, 99] {
            let json = format!(r#"{{"process_version": {v}}}"#);
            assert!(
                matches!(EditRecipe::from_json(&json), Err(RecipeError::UnsupportedVersion(x)) if x == v),
                "{v}"
            );
        }
        assert!(matches!(EditRecipe::from_json("{"), Err(RecipeError::Json(_))));
    }

    #[test]
    fn clamps_new_panels() {
        let mut r = EditRecipe {
            vibrance: 500.0,
            clarity: -300.0,
            dehaze: 101.0,
            ..Default::default()
        };
        r.hsl[7].hue = -250.0;
        r.tone_curve.split_shadows = -10.0;
        r.tone_curve.point = vec![CurvePoint { x: -5.0, y: 400.0 }];
        let c = r.clamped();
        assert_eq!(c.vibrance, 100.0);
        assert_eq!((c.clarity, c.dehaze), (-100.0, 100.0));
        assert_eq!(c.hsl[7].hue, -100.0);
        assert_eq!(c.tone_curve.split_shadows, limits::SPLIT.0);
        assert_eq!(c.tone_curve.point[0], CurvePoint { x: 0.0, y: 255.0 });
    }

    #[test]
    fn lens_corrections_roundtrip_default_and_clamp() {
        let mut r = EditRecipe {
            lens: LensCorrection {
                profile: true,
                profile_lens: Some(ProfileLens {
                    maker: "Sony".into(),
                    model: "FE 28-70mm f/3.5-5.6 OSS".into(),
                }),
                profile_distortion: 150.0,
                profile_vignetting: 0.0,
                remove_ca: true,
                distortion: -20.0,
                vignetting: 35.0,
                vignette_midpoint: 70.0,
            },
            ..Default::default()
        };
        assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);

        // Recipes from before lens corrections load with everything off.
        let old = EditRecipe::from_json(r#"{"process_version": 1, "exposure": 0.5}"#).unwrap();
        assert_eq!(old.lens, LensCorrection::default());
        assert!(!old.lens.profile && !old.lens.remove_ca);
        // A partial lens object keeps the other defaults.
        let partial = EditRecipe::from_json(r#"{"lens": {"profile": true}}"#).unwrap();
        assert_eq!(partial.lens.profile_distortion, 100.0);
        assert_eq!(partial.lens.vignette_midpoint, 50.0);

        r.lens.profile_distortion = 500.0;
        r.lens.distortion = -300.0;
        r.lens.vignette_midpoint = f32::NAN;
        let c = r.clamped();
        assert_eq!(c.lens.profile_distortion, limits::LENS_AMOUNT.1);
        assert_eq!(c.lens.distortion, -100.0);
        assert_eq!(c.lens.vignette_midpoint, 50.0);
    }

    #[test]
    fn non_finite_values_become_neutral() {
        let mut r = EditRecipe {
            exposure: f32::NAN,
            contrast: f32::INFINITY,
            saturation: f32::NEG_INFINITY,
            white_balance: WhiteBalance::Custom {
                temperature: f32::NAN,
                tint: 0.0,
            },
            ..Default::default()
        };
        r.hsl[2].luminance = f32::NAN;
        r.tone_curve.split_midtones = f32::NAN;
        r.tone_curve.lights = f32::NAN;
        r.tone_curve.point = vec![
            CurvePoint { x: 0.0, y: 0.0 },
            CurvePoint { x: f32::NAN, y: 30.0 },
            CurvePoint { x: 255.0, y: 255.0 },
        ];
        let c = r.clamped();
        assert_eq!(c.exposure, 0.0);
        assert_eq!(c.contrast, 0.0);
        assert_eq!(c.saturation, 0.0);
        assert_eq!(c.white_balance, WhiteBalance::AsShot);
        assert_eq!(c.hsl[2].luminance, 0.0);
        assert_eq!(c.tone_curve.split_midtones, ToneCurve::default().split_midtones);
        assert_eq!(c.tone_curve.lights, 0.0);
        assert_eq!(c.tone_curve.point.len(), 2, "the NaN point is dropped");
        // And the result renders without NaN anywhere in the curve table.
        let lut = crate::curve::bake(&c.tone_curve);
        assert!(lut.iter().flatten().all(|v| v.is_finite()));
    }
}
