//! The Detail panel's settings: sharpening and noise reduction.

use serde::{Deserialize, Serialize};

use super::{clamp_or, limits};

/// Capture sharpening. Amount 0..150, radius 0.5..3.0 pixels, detail and masking 0..100.
/// An amount of 0 turns it off.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sharpening {
    pub amount: f32,
    pub radius: f32,
    /// How much fine detail is sharpened before halos are held back; higher sharpens more.
    pub detail: f32,
    /// Restricts sharpening to edges; 0 sharpens everywhere.
    pub masking: f32,
}

impl Default for Sharpening {
    fn default() -> Self {
        Self {
            amount: 0.0,
            radius: 1.0,
            detail: 25.0,
            masking: 0.0,
        }
    }
}

/// Noise reduction. Every slider is 0..100; luminance and color of 0 turn each part off.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoiseReduction {
    pub luminance: f32,
    pub luminance_detail: f32,
    pub luminance_contrast: f32,
    pub color: f32,
    pub color_detail: f32,
    pub color_smoothness: f32,
}

impl Default for NoiseReduction {
    fn default() -> Self {
        Self {
            luminance: 0.0,
            luminance_detail: 50.0,
            luminance_contrast: 0.0,
            color: 0.0,
            color_detail: 50.0,
            color_smoothness: 50.0,
        }
    }
}

impl Sharpening {
    pub fn clamped(&self) -> Self {
        let d = Self::default();
        Self {
            amount: clamp_or(self.amount, limits::SHARPEN_AMOUNT, d.amount),
            radius: clamp_or(self.radius, limits::SHARPEN_RADIUS, d.radius),
            detail: clamp_or(self.detail, limits::PERCENT, d.detail),
            masking: clamp_or(self.masking, limits::PERCENT, d.masking),
        }
    }
}

impl NoiseReduction {
    pub fn clamped(&self) -> Self {
        let d = Self::default();
        let p = |v: f32, n: f32| clamp_or(v, limits::PERCENT, n);
        Self {
            luminance: p(self.luminance, d.luminance),
            luminance_detail: p(self.luminance_detail, d.luminance_detail),
            luminance_contrast: p(self.luminance_contrast, d.luminance_contrast),
            color: p(self.color, d.color),
            color_detail: p(self.color_detail, d.color_detail),
            color_smoothness: p(self.color_smoothness, d.color_smoothness),
        }
    }
}
