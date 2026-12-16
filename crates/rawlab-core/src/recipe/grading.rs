//! Color Grading settings: shadow, midtone, highlight and global color wheels, plus how the
//! three ranges blend and where they meet.

use serde::{Deserialize, Serialize};

use super::clamp_or;

/// Slider ranges of the Color Grading panel, as in Lightroom.
pub mod grade_limits {
    /// Wheel hue in degrees.
    pub const HUE: (f32, f32) = (0.0, 360.0);
    /// Wheel saturation and Blending.
    pub const SATURATION: (f32, f32) = (0.0, 100.0);
    /// Wheel luminance and Balance.
    pub const LUMINANCE: (f32, f32) = (-100.0, 100.0);
    /// Blending default: the ranges overlap by half.
    pub const BLENDING_DEFAULT: f32 = 50.0;
}

/// One color wheel: a tint (hue and how strong) and a brightness change.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GradeWheel {
    /// 0..360 degrees.
    pub hue: f32,
    /// 0..100
    pub saturation: f32,
    /// -100..+100
    pub luminance: f32,
}

impl GradeWheel {
    fn clamped(self) -> Self {
        use grade_limits::*;
        Self {
            hue: clamp_or(self.hue, HUE, 0.0),
            saturation: clamp_or(self.saturation, SATURATION, 0.0),
            luminance: clamp_or(self.luminance, LUMINANCE, 0.0),
        }
    }

    /// Whether the wheel changes nothing (hue alone has no effect without saturation).
    pub fn is_neutral(&self) -> bool {
        self.saturation == 0.0 && self.luminance == 0.0
    }
}

/// The Color Grading panel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorGrading {
    pub shadows: GradeWheel,
    pub midtones: GradeWheel,
    pub highlights: GradeWheel,
    /// Applies to every tone.
    pub global: GradeWheel,
    /// How far the shadow, midtone and highlight ranges overlap, 0..100.
    pub blending: f32,
    /// Moves the split between the ranges: positive gives highlights more of the photo,
    /// -100..+100.
    pub balance: f32,
}

impl Default for ColorGrading {
    fn default() -> Self {
        Self {
            shadows: GradeWheel::default(),
            midtones: GradeWheel::default(),
            highlights: GradeWheel::default(),
            global: GradeWheel::default(),
            blending: grade_limits::BLENDING_DEFAULT,
            balance: 0.0,
        }
    }
}

impl ColorGrading {
    /// Every value in range; NaN and infinite values become neutral.
    pub fn clamped(&self) -> Self {
        use grade_limits::*;
        Self {
            shadows: self.shadows.clamped(),
            midtones: self.midtones.clamped(),
            highlights: self.highlights.clamped(),
            global: self.global.clamped(),
            blending: clamp_or(self.blending, SATURATION, BLENDING_DEFAULT),
            balance: clamp_or(self.balance, LUMINANCE, 0.0),
        }
    }

    /// The four wheels: shadows, midtones, highlights, global.
    pub fn wheels(&self) -> [GradeWheel; 4] {
        [self.shadows, self.midtones, self.highlights, self.global]
    }

    /// Whether grading changes nothing, so the stage can be skipped. Blending and Balance
    /// only matter when a wheel is set.
    pub fn is_neutral(&self) -> bool {
        self.wheels().iter().all(GradeWheel::is_neutral)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_neutral_and_clamping_fixes_bad_values() {
        let d = ColorGrading::default();
        assert!(d.is_neutral());
        assert_eq!(d.blending, 50.0);
        let mut g = d;
        g.balance = 30.0;
        assert!(g.is_neutral(), "balance alone changes nothing");
        g.shadows = GradeWheel {
            hue: 400.0,
            saturation: f32::NAN,
            luminance: -150.0,
        };
        g.blending = f32::INFINITY;
        let c = g.clamped();
        assert_eq!(
            c.shadows,
            GradeWheel {
                hue: 360.0,
                saturation: 0.0,
                luminance: -100.0
            }
        );
        assert_eq!(c.blending, 50.0);
        assert!(!c.is_neutral());
    }

    #[test]
    fn a_partial_json_fills_in_defaults() {
        let g: ColorGrading = serde_json::from_str(r#"{"midtones":{"hue":200}}"#).unwrap();
        assert_eq!(g.midtones.hue, 200.0);
        assert_eq!(g.midtones.saturation, 0.0);
        assert_eq!(g.blending, 50.0);
    }
}
