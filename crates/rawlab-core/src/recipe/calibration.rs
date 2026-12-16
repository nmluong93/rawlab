//! Calibration settings: the shadows tint and the hue and saturation of the red, green and
//! blue primaries.

use serde::{Deserialize, Serialize};

use super::clamp_or;
use super::edit::limits;

/// The Calibration panel. Every value is -100..+100, 0 changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Calibration {
    /// Green (negative) to magenta (positive), in the shadows.
    pub shadows_tint: f32,
    /// Positive turns red toward yellow, negative toward magenta.
    pub red_hue: f32,
    pub red_saturation: f32,
    /// Positive turns green toward cyan, negative toward yellow.
    pub green_hue: f32,
    pub green_saturation: f32,
    /// Positive turns blue toward magenta, negative toward cyan.
    pub blue_hue: f32,
    pub blue_saturation: f32,
}

impl Calibration {
    /// Every value in range; NaN and infinite values become 0.
    pub fn clamped(&self) -> Self {
        let t = |v: f32| clamp_or(v, limits::TONE, 0.0);
        Self {
            shadows_tint: t(self.shadows_tint),
            red_hue: t(self.red_hue),
            red_saturation: t(self.red_saturation),
            green_hue: t(self.green_hue),
            green_saturation: t(self.green_saturation),
            blue_hue: t(self.blue_hue),
            blue_saturation: t(self.blue_saturation),
        }
    }

    /// Hue and saturation of the red, green and blue primaries.
    pub fn primaries(&self) -> [(f32, f32); 3] {
        [
            (self.red_hue, self.red_saturation),
            (self.green_hue, self.green_saturation),
            (self.blue_hue, self.blue_saturation),
        ]
    }

    /// Whether the primaries are untouched, so the color matrix stays as it is.
    pub fn primaries_neutral(&self) -> bool {
        self.primaries().iter().all(|&(h, s)| h == 0.0 && s == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_and_reports_neutral_primaries() {
        let c = Calibration {
            shadows_tint: 300.0,
            red_hue: f32::NAN,
            ..Default::default()
        }
        .clamped();
        assert_eq!((c.shadows_tint, c.red_hue), (100.0, 0.0));
        assert!(c.primaries_neutral(), "the shadows tint is not a primary");
        let c = Calibration {
            blue_saturation: -20.0,
            ..Default::default()
        };
        assert!(!c.primaries_neutral());
        assert_eq!(c.primaries()[2], (0.0, -20.0));
    }
}
