//! The settings of each Develop panel that is more than one number: white balance, tone
//! curve, color mixer and lens corrections.

use serde::{Deserialize, Serialize};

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
