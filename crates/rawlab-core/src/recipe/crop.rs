//! The Crop & Straighten tool's settings.

use serde::{Deserialize, Serialize};

use super::{clamp_or, limits};

/// Crop rectangle and straighten angle. The rectangle is in 0..1 coordinates of the upright
/// photo after it is turned by `angle` about its centre, on a canvas of the photo's own size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    /// Straighten angle in degrees, -45..+45; positive turns the picture clockwise.
    pub angle: f32,
}

impl Default for Crop {
    fn default() -> Self {
        Self {
            left: 0.0,
            top: 0.0,
            right: 1.0,
            bottom: 1.0,
            angle: 0.0,
        }
    }
}

/// Smallest crop side, as a fraction of the photo, so a crop never becomes empty.
pub const MIN_CROP_SIDE: f32 = 0.01;

impl Crop {
    /// True when the crop changes nothing.
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    /// A copy with the rectangle inside 0..1, at least [`MIN_CROP_SIDE`] wide and tall, and the
    /// angle in range. A rectangle that cannot be repaired (NaN, or inverted) becomes the full
    /// frame.
    pub fn clamped(&self) -> Self {
        let full = Self::default();
        let angle = clamp_or(self.angle, limits::ANGLE, 0.0);
        let side = |a: f32, b: f32| -> Option<(f32, f32)> {
            if !a.is_finite() || !b.is_finite() {
                return None;
            }
            let (a, b) = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
            (b - a >= MIN_CROP_SIDE - 1e-6).then_some((a, b))
        };
        match (side(self.left, self.right), side(self.top, self.bottom)) {
            (Some((left, right)), Some((top, bottom))) => Self {
                left,
                top,
                right,
                bottom,
                angle,
            },
            _ => Self { angle, ..full },
        }
    }
}
