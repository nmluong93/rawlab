//! The non-destructive edit recipe: every adjustment the user makes to one photo.

use serde::{Deserialize, Serialize};

/// Current processing math. Bump only together with a new code path for the new math;
/// recipes keep the version they were made with so their look never changes silently.
pub const CURRENT_PROCESS_VERSION: u32 = 1;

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
        }
    }
}

/// Slider limits, shared by the UI and by [`EditRecipe::clamped`].
pub mod limits {
    pub const EXPOSURE: (f32, f32) = (-5.0, 5.0);
    pub const TONE: (f32, f32) = (-100.0, 100.0);
    pub const TEMPERATURE: (f32, f32) = (2000.0, 50000.0);
    pub const TINT: (f32, f32) = (-150.0, 150.0);
}

impl EditRecipe {
    /// A copy with every value inside its slider range.
    pub fn clamped(&self) -> Self {
        let t = |v: f32| v.clamp(limits::TONE.0, limits::TONE.1);
        Self {
            process_version: self.process_version,
            white_balance: match self.white_balance {
                WhiteBalance::AsShot => WhiteBalance::AsShot,
                WhiteBalance::Custom { temperature, tint } => WhiteBalance::Custom {
                    temperature: temperature.clamp(limits::TEMPERATURE.0, limits::TEMPERATURE.1),
                    tint: tint.clamp(limits::TINT.0, limits::TINT.1),
                },
            },
            exposure: self.exposure.clamp(limits::EXPOSURE.0, limits::EXPOSURE.1),
            contrast: t(self.contrast),
            highlights: t(self.highlights),
            shadows: t(self.shadows),
            whites: t(self.whites),
            blacks: t(self.blacks),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("recipe serializes")
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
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
}
