//! The single mapping table from a slider to the recipe field it edits.

use rawlab_core::EditRecipe;

use super::channels::{GradeRange, HslChannel};
use super::controls::Slider;
use super::params::{CalibrationParam, CurveParam, DetailParam, EffectParam, LensParam};

/// The one place that maps a slider to its recipe field. `field` and `field_mut` are both
/// generated from it, so adding a slider means one line here (plus its label and range).
/// White balance is not a single field (it switches As Shot to Custom), so it maps to `None`.
macro_rules! slider_field {
    ($slider:expr, $r:expr $(, $m:ident)?) => {
        match $slider {
            Slider::Temperature | Slider::Tint => None,
            Slider::Exposure => Some(&$($m)? $r.exposure),
            Slider::Contrast => Some(&$($m)? $r.contrast),
            Slider::Highlights => Some(&$($m)? $r.highlights),
            Slider::Shadows => Some(&$($m)? $r.shadows),
            Slider::Whites => Some(&$($m)? $r.whites),
            Slider::Blacks => Some(&$($m)? $r.blacks),
            Slider::Texture => Some(&$($m)? $r.texture),
            Slider::Clarity => Some(&$($m)? $r.clarity),
            Slider::Dehaze => Some(&$($m)? $r.dehaze),
            Slider::Vibrance => Some(&$($m)? $r.vibrance),
            Slider::Saturation => Some(&$($m)? $r.saturation),
            Slider::Curve(p) => Some(match p {
                CurveParam::Highlights => &$($m)? $r.tone_curve.highlights,
                CurveParam::Lights => &$($m)? $r.tone_curve.lights,
                CurveParam::Darks => &$($m)? $r.tone_curve.darks,
                CurveParam::Shadows => &$($m)? $r.tone_curve.shadows,
                CurveParam::SplitShadows => &$($m)? $r.tone_curve.split_shadows,
                CurveParam::SplitMidtones => &$($m)? $r.tone_curve.split_midtones,
                CurveParam::SplitHighlights => &$($m)? $r.tone_curve.split_highlights,
            }),
            Slider::Hsl(i, ch) => Some(match ch {
                HslChannel::Hue => &$($m)? $r.hsl[i].hue,
                HslChannel::Saturation => &$($m)? $r.hsl[i].saturation,
                HslChannel::Luminance => &$($m)? $r.hsl[i].luminance,
            }),
            Slider::Grade(range, ch) => {
                let g = &$($m)? $r.color_grading;
                let w = match range {
                    GradeRange::Shadows => &$($m)? g.shadows,
                    GradeRange::Midtones => &$($m)? g.midtones,
                    GradeRange::Highlights => &$($m)? g.highlights,
                    GradeRange::Global => &$($m)? g.global,
                };
                Some(match ch {
                    HslChannel::Hue => &$($m)? w.hue,
                    HslChannel::Saturation => &$($m)? w.saturation,
                    HslChannel::Luminance => &$($m)? w.luminance,
                })
            }
            Slider::GradeBlending => Some(&$($m)? $r.color_grading.blending),
            Slider::GradeBalance => Some(&$($m)? $r.color_grading.balance),
            Slider::Effect(p) => {
                let e = &$($m)? $r.effects;
                Some(match p {
                    EffectParam::VignetteAmount => &$($m)? e.vignette_amount,
                    EffectParam::VignetteMidpoint => &$($m)? e.vignette_midpoint,
                    EffectParam::VignetteRoundness => &$($m)? e.vignette_roundness,
                    EffectParam::VignetteFeather => &$($m)? e.vignette_feather,
                    EffectParam::VignetteHighlights => &$($m)? e.vignette_highlights,
                    EffectParam::GrainAmount => &$($m)? e.grain_amount,
                    EffectParam::GrainSize => &$($m)? e.grain_size,
                    EffectParam::GrainRoughness => &$($m)? e.grain_roughness,
                })
            }
            Slider::Calibration(p) => {
                let c = &$($m)? $r.calibration;
                Some(match p {
                    CalibrationParam::ShadowsTint => &$($m)? c.shadows_tint,
                    CalibrationParam::RedHue => &$($m)? c.red_hue,
                    CalibrationParam::RedSaturation => &$($m)? c.red_saturation,
                    CalibrationParam::GreenHue => &$($m)? c.green_hue,
                    CalibrationParam::GreenSaturation => &$($m)? c.green_saturation,
                    CalibrationParam::BlueHue => &$($m)? c.blue_hue,
                    CalibrationParam::BlueSaturation => &$($m)? c.blue_saturation,
                })
            }
            Slider::Lens(p) => Some(match p {
                LensParam::ProfileDistortion => &$($m)? $r.lens.profile_distortion,
                LensParam::ProfileVignetting => &$($m)? $r.lens.profile_vignetting,
                LensParam::Distortion => &$($m)? $r.lens.distortion,
                LensParam::Vignetting => &$($m)? $r.lens.vignetting,
                LensParam::Midpoint => &$($m)? $r.lens.vignette_midpoint,
            }),
            Slider::Detail(p) => Some(match p {
                DetailParam::Amount => &$($m)? $r.sharpening.amount,
                DetailParam::Radius => &$($m)? $r.sharpening.radius,
                DetailParam::Detail => &$($m)? $r.sharpening.detail,
                DetailParam::Masking => &$($m)? $r.sharpening.masking,
                DetailParam::Luminance => &$($m)? $r.noise_reduction.luminance,
                DetailParam::LuminanceDetail => &$($m)? $r.noise_reduction.luminance_detail,
                DetailParam::LuminanceContrast => &$($m)? $r.noise_reduction.luminance_contrast,
                DetailParam::Color => &$($m)? $r.noise_reduction.color,
                DetailParam::ColorDetail => &$($m)? $r.noise_reduction.color_detail,
                DetailParam::ColorSmoothness => &$($m)? $r.noise_reduction.color_smoothness,
            }),
        }
    };
}

impl Slider {
    /// The recipe field this slider edits; `None` for white balance.
    pub(in crate::state) fn field(self, r: &EditRecipe) -> Option<&f32> {
        slider_field!(self, r)
    }

    /// The recipe field this slider edits, for writing; `None` for white balance.
    pub(in crate::state) fn field_mut(self, r: &mut EditRecipe) -> Option<&mut f32> {
        slider_field!(self, r, mut)
    }
}
