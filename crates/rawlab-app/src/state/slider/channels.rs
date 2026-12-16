//! The channel pickers of the Develop panel: color mixer property and point-curve channel.

use rawlab_core::{CurvePoint, ToneCurve};

/// Which property of a color mixer range a slider changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HslChannel {
    Hue,
    Saturation,
    Luminance,
}

impl HslChannel {
    pub const ALL: [HslChannel; 3] = [HslChannel::Hue, HslChannel::Saturation, HslChannel::Luminance];

    pub fn label(self) -> &'static str {
        match self {
            HslChannel::Hue => "Hue",
            HslChannel::Saturation => "Saturation",
            HslChannel::Luminance => "Luminance",
        }
    }
}

/// Which point curve the curve editor shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveChannel {
    Rgb,
    Red,
    Green,
    Blue,
}

impl CurveChannel {
    pub const ALL: [CurveChannel; 4] = [
        CurveChannel::Rgb,
        CurveChannel::Red,
        CurveChannel::Green,
        CurveChannel::Blue,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CurveChannel::Rgb => "RGB",
            CurveChannel::Red => "Red",
            CurveChannel::Green => "Green",
            CurveChannel::Blue => "Blue",
        }
    }

    pub(in crate::state) fn points(self, c: &ToneCurve) -> &Vec<CurvePoint> {
        match self {
            CurveChannel::Rgb => &c.point,
            CurveChannel::Red => &c.red,
            CurveChannel::Green => &c.green,
            CurveChannel::Blue => &c.blue,
        }
    }

    pub(in crate::state) fn points_mut(self, c: &mut ToneCurve) -> &mut Vec<CurvePoint> {
        match self {
            CurveChannel::Rgb => &mut c.point,
            CurveChannel::Red => &mut c.red,
            CurveChannel::Green => &mut c.green,
            CurveChannel::Blue => &mut c.blue,
        }
    }
}

/// Which Color Grading wheel a slider changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GradeRange {
    Shadows,
    Midtones,
    Highlights,
    Global,
}

impl GradeRange {
    pub const ALL: [GradeRange; 4] = [
        GradeRange::Shadows,
        GradeRange::Midtones,
        GradeRange::Highlights,
        GradeRange::Global,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GradeRange::Shadows => "Shadows",
            GradeRange::Midtones => "Midtones",
            GradeRange::Highlights => "Highlights",
            GradeRange::Global => "Global",
        }
    }
}
