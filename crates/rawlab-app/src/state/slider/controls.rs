//! Which sliders exist, their labels, ranges and defaults, and which recipe field each one
//! edits.

use rawlab_core::recipe::{HSL_BANDS, ProcessVersion, grade_limits, limits};
use rawlab_core::{EditRecipe, ToneCurve};

use super::channels::{GradeRange, HslChannel};
use super::params::{CalibrationParam, CurveParam, DetailParam, EffectParam, LensParam};

/// Every slider in the Develop panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Temperature,
    Tint,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Whites,
    Blacks,
    Texture,
    Clarity,
    Dehaze,
    Vibrance,
    Saturation,
    Curve(CurveParam),
    /// Color mixer: range index into `HSL_BANDS`, and the property.
    Hsl(usize, HslChannel),
    /// Color Grading: a wheel's hue, saturation or luminance, and the panel's Blending and
    /// Balance.
    Grade(GradeRange, HslChannel),
    GradeBlending,
    GradeBalance,
    Calibration(CalibrationParam),
    Effect(EffectParam),
    Lens(LensParam),
    Detail(DetailParam),
}

impl Slider {
    /// Whether the slider needs the local guides (Texture, Clarity, Dehaze, and Highlights
    /// and Shadows from process version 5), which are built on the GPU the first time they
    /// are used.
    pub fn needs_guides(self, process: ProcessVersion) -> bool {
        match self {
            Slider::Texture | Slider::Clarity | Slider::Dehaze => true,
            Slider::Highlights | Slider::Shadows => process.local_highlights_shadows(),
            _ => false,
        }
    }

    /// The Basic panel: white balance and tone.
    pub const BASIC: [Slider; 8] = [
        Slider::Temperature,
        Slider::Tint,
        Slider::Exposure,
        Slider::Contrast,
        Slider::Highlights,
        Slider::Shadows,
        Slider::Whites,
        Slider::Blacks,
    ];

    /// The Presence section of the Basic panel, in Lightroom's order.
    pub const PRESENCE: [Slider; 5] = [
        Slider::Texture,
        Slider::Clarity,
        Slider::Dehaze,
        Slider::Vibrance,
        Slider::Saturation,
    ];

    /// The sliders the Auto button sets, in panel order.
    pub const AUTO: [Slider; 8] = [
        Slider::Exposure,
        Slider::Contrast,
        Slider::Highlights,
        Slider::Shadows,
        Slider::Whites,
        Slider::Blacks,
        Slider::Vibrance,
        Slider::Saturation,
    ];

    /// Tone curve region sliders, in Lightroom's order.
    pub const CURVE_REGIONS: [Slider; 4] = [
        Slider::Curve(CurveParam::Highlights),
        Slider::Curve(CurveParam::Lights),
        Slider::Curve(CurveParam::Darks),
        Slider::Curve(CurveParam::Shadows),
    ];

    /// Tone curve split points.
    pub const CURVE_SPLITS: [Slider; 3] = [
        Slider::Curve(CurveParam::SplitShadows),
        Slider::Curve(CurveParam::SplitMidtones),
        Slider::Curve(CurveParam::SplitHighlights),
    ];

    /// Amounts of the lens profile, in Lightroom's order.
    pub const LENS_PROFILE: [Slider; 2] = [
        Slider::Lens(LensParam::ProfileDistortion),
        Slider::Lens(LensParam::ProfileVignetting),
    ];

    /// Manual lens corrections.
    pub const LENS_MANUAL: [Slider; 3] = [
        Slider::Lens(LensParam::Distortion),
        Slider::Lens(LensParam::Vignetting),
        Slider::Lens(LensParam::Midpoint),
    ];

    /// Sharpening, in Lightroom's order.
    pub const SHARPENING: [Slider; 4] = [
        Slider::Detail(DetailParam::Amount),
        Slider::Detail(DetailParam::Radius),
        Slider::Detail(DetailParam::Detail),
        Slider::Detail(DetailParam::Masking),
    ];

    /// Noise reduction, in Lightroom's order.
    pub const NOISE_REDUCTION: [Slider; 6] = [
        Slider::Detail(DetailParam::Luminance),
        Slider::Detail(DetailParam::LuminanceDetail),
        Slider::Detail(DetailParam::LuminanceContrast),
        Slider::Detail(DetailParam::Color),
        Slider::Detail(DetailParam::ColorDetail),
        Slider::Detail(DetailParam::ColorSmoothness),
    ];

    /// The color mixer sliders for one property, one per color range.
    pub fn hsl(channel: HslChannel) -> [Slider; 8] {
        std::array::from_fn(|i| Slider::Hsl(i, channel))
    }

    /// The Calibration panel, in Lightroom's order.
    pub const CALIBRATION: [Slider; 7] = [
        Slider::Calibration(CalibrationParam::ShadowsTint),
        Slider::Calibration(CalibrationParam::RedHue),
        Slider::Calibration(CalibrationParam::RedSaturation),
        Slider::Calibration(CalibrationParam::GreenHue),
        Slider::Calibration(CalibrationParam::GreenSaturation),
        Slider::Calibration(CalibrationParam::BlueHue),
        Slider::Calibration(CalibrationParam::BlueSaturation),
    ];

    /// Post-crop vignetting, in Lightroom's order.
    pub const VIGNETTE: [Slider; 5] = [
        Slider::Effect(EffectParam::VignetteAmount),
        Slider::Effect(EffectParam::VignetteMidpoint),
        Slider::Effect(EffectParam::VignetteRoundness),
        Slider::Effect(EffectParam::VignetteFeather),
        Slider::Effect(EffectParam::VignetteHighlights),
    ];

    /// Grain, in Lightroom's order.
    pub const GRAIN: [Slider; 3] = [
        Slider::Effect(EffectParam::GrainAmount),
        Slider::Effect(EffectParam::GrainSize),
        Slider::Effect(EffectParam::GrainRoughness),
    ];

    /// One Color Grading wheel's sliders: hue, saturation, luminance.
    pub fn grade(range: GradeRange) -> [Slider; 3] {
        HslChannel::ALL.map(|ch| Slider::Grade(range, ch))
    }

    /// Every slider (History labels, and tests that check each one maps to the recipe).
    pub fn every() -> Vec<Slider> {
        let mut v: Vec<Slider> = Self::BASIC.into();
        v.extend(Self::PRESENCE);
        v.extend(Self::CURVE_REGIONS);
        v.extend(Self::CURVE_SPLITS);
        for ch in HslChannel::ALL {
            v.extend(Self::hsl(ch));
        }
        for range in GradeRange::ALL {
            v.extend(Self::grade(range));
        }
        v.extend([Slider::GradeBlending, Slider::GradeBalance]);
        v.extend(Self::CALIBRATION);
        v.extend(Self::VIGNETTE);
        v.extend(Self::GRAIN);
        v.extend(Self::LENS_PROFILE);
        v.extend(Self::LENS_MANUAL);
        v.extend(Self::SHARPENING);
        v.extend(Self::NOISE_REDUCTION);
        v
    }

    pub fn label(self) -> &'static str {
        match self {
            Slider::Temperature => "Temp",
            Slider::Tint => "Tint",
            Slider::Exposure => "Exposure",
            Slider::Contrast => "Contrast",
            Slider::Highlights => "Highlights",
            Slider::Shadows => "Shadows",
            Slider::Whites => "Whites",
            Slider::Blacks => "Blacks",
            Slider::Texture => "Texture",
            Slider::Clarity => "Clarity",
            Slider::Dehaze => "Dehaze",
            Slider::Vibrance => "Vibrance",
            Slider::Saturation => "Saturation",
            Slider::Curve(p) => match p {
                CurveParam::Highlights => "Highlights",
                CurveParam::Lights => "Lights",
                CurveParam::Darks => "Darks",
                CurveParam::Shadows => "Shadows",
                CurveParam::SplitShadows => "Shadow split",
                CurveParam::SplitMidtones => "Midtone split",
                CurveParam::SplitHighlights => "Highlight split",
            },
            Slider::Hsl(i, _) => HSL_BANDS[i],
            Slider::Grade(_, ch) => ch.label(),
            Slider::GradeBlending => "Blending",
            Slider::GradeBalance => "Balance",
            Slider::Effect(p) => match p {
                EffectParam::VignetteAmount | EffectParam::GrainAmount => "Amount",
                EffectParam::VignetteMidpoint => "Midpoint",
                EffectParam::VignetteRoundness => "Roundness",
                EffectParam::VignetteFeather => "Feather",
                EffectParam::VignetteHighlights => "Highlights",
                EffectParam::GrainSize => "Size",
                EffectParam::GrainRoughness => "Roughness",
            },
            Slider::Calibration(p) => match p {
                CalibrationParam::ShadowsTint => "Tint",
                CalibrationParam::RedHue | CalibrationParam::GreenHue | CalibrationParam::BlueHue => "Hue",
                _ => "Saturation",
            },
            Slider::Lens(p) => match p {
                LensParam::ProfileDistortion | LensParam::Distortion => "Distortion",
                LensParam::ProfileVignetting | LensParam::Vignetting => "Vignetting",
                LensParam::Midpoint => "Midpoint",
            },
            Slider::Detail(p) => match p {
                DetailParam::Amount => "Amount",
                DetailParam::Radius => "Radius",
                DetailParam::Detail | DetailParam::LuminanceDetail | DetailParam::ColorDetail => "Detail",
                DetailParam::Masking => "Masking",
                DetailParam::Luminance => "Luminance",
                DetailParam::LuminanceContrast => "Contrast",
                DetailParam::Color => "Color",
                DetailParam::ColorSmoothness => "Smoothness",
            },
        }
    }

    /// The name in the History panel, with the panel or color where the label alone is
    /// ambiguous ("Highlights" is in Basic and in the curve).
    pub fn history_label(self) -> String {
        let label = self.label();
        match self {
            Slider::Curve(_) => format!("Curve {label}"),
            Slider::Hsl(_, ch) => format!("{} {label}", ch.label()),
            Slider::Grade(range, _) => format!("{} {label}", range.label()),
            Slider::GradeBlending | Slider::GradeBalance => format!("Grading {label}"),
            Slider::Effect(
                EffectParam::GrainAmount | EffectParam::GrainSize | EffectParam::GrainRoughness,
            ) => format!("Grain {label}"),
            Slider::Effect(_) => format!("Vignette {label}"),
            Slider::Calibration(p) => {
                let group = match p {
                    CalibrationParam::ShadowsTint => "Shadows",
                    CalibrationParam::RedHue | CalibrationParam::RedSaturation => "Red Primary",
                    CalibrationParam::GreenHue | CalibrationParam::GreenSaturation => "Green Primary",
                    CalibrationParam::BlueHue | CalibrationParam::BlueSaturation => "Blue Primary",
                };
                format!("Calibration {group} {label}")
            }
            Slider::Lens(_) => format!("Lens {label}"),
            Slider::Detail(
                DetailParam::Amount | DetailParam::Radius | DetailParam::Detail | DetailParam::Masking,
            ) => format!("Sharpening {label}"),
            Slider::Detail(_) => format!("Noise Reduction {label}"),
            _ => label.to_string(),
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Slider::Temperature => limits::TEMPERATURE,
            Slider::Tint => limits::TINT,
            Slider::Exposure => limits::EXPOSURE,
            Slider::Curve(
                CurveParam::SplitShadows | CurveParam::SplitMidtones | CurveParam::SplitHighlights,
            ) => limits::SPLIT,
            Slider::Grade(_, HslChannel::Hue) => grade_limits::HUE,
            Slider::Grade(_, HslChannel::Saturation) | Slider::GradeBlending => grade_limits::SATURATION,
            Slider::Grade(_, HslChannel::Luminance) | Slider::GradeBalance => grade_limits::LUMINANCE,
            Slider::Effect(EffectParam::VignetteAmount | EffectParam::VignetteRoundness) => limits::TONE,
            Slider::Effect(_) => limits::PERCENT,
            Slider::Lens(LensParam::ProfileDistortion | LensParam::ProfileVignetting) => limits::LENS_AMOUNT,
            Slider::Lens(LensParam::Midpoint) => limits::MIDPOINT,
            Slider::Detail(DetailParam::Amount) => limits::SHARPEN_AMOUNT,
            Slider::Detail(DetailParam::Radius) => limits::SHARPEN_RADIUS,
            Slider::Detail(_) => limits::PERCENT,
            _ => limits::TONE,
        }
    }

    /// Value after a reset (double-click). White balance resets to As Shot separately.
    pub(in crate::state) fn default_value(self) -> f32 {
        let d = ToneCurve::default();
        if let Slider::Lens(_) | Slider::Detail(_) | Slider::GradeBlending | Slider::Effect(_) = self {
            return *self
                .field(&EditRecipe::default())
                .expect("lens, detail, grading and effects sliders map to a field");
        }
        match self {
            Slider::Curve(CurveParam::SplitShadows) => d.split_shadows,
            Slider::Curve(CurveParam::SplitMidtones) => d.split_midtones,
            Slider::Curve(CurveParam::SplitHighlights) => d.split_highlights,
            _ => 0.0,
        }
    }

    /// Fine step used by keyboard nudges and the drag speed.
    pub fn step(self) -> f32 {
        match self {
            Slider::Temperature => 50.0,
            Slider::Exposure => 0.05,
            Slider::Detail(DetailParam::Radius) => 0.1,
            _ => 1.0,
        }
    }

    /// See [`super::is_widget_snap`].
    pub fn is_snap_of(self, current: f32, shown: f32) -> bool {
        super::is_widget_snap(current, shown, self.step(), self.range())
    }

    /// Decimals shown in the value box.
    pub fn decimals(self) -> usize {
        match self {
            Slider::Exposure => 2,
            Slider::Detail(DetailParam::Radius) => 1,
            _ => 0,
        }
    }
}
