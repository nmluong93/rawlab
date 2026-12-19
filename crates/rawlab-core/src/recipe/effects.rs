//! Effects settings: post-crop vignetting and grain.

use serde::{Deserialize, Serialize};

use super::clamp_or;
use super::edit::limits;

/// The Effects panel. Ranges and defaults are Lightroom's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    /// Post-crop vignetting: -100 (dark corners) .. +100 (light corners).
    pub vignette_amount: f32,
    /// Where the falloff starts, 0 (near the centre) .. 100 (near the corners). Default 50.
    pub vignette_midpoint: f32,
    /// -100 (rounded rectangle) .. 0 (ellipse fitting the crop) .. +100 (circle).
    pub vignette_roundness: f32,
    /// How soft the falloff is, 0..100. Default 50.
    pub vignette_feather: f32,
    /// How much a dark vignette spares bright areas, 0..100.
    pub vignette_highlights: f32,
    /// Grain strength, 0..100.
    pub grain_amount: f32,
    /// Grain size, 0..100. Default 25.
    pub grain_size: f32,
    /// How uneven the grain is, 0..100. Default 50.
    pub grain_roughness: f32,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            vignette_amount: 0.0,
            vignette_midpoint: 50.0,
            vignette_roundness: 0.0,
            vignette_feather: 50.0,
            vignette_highlights: 0.0,
            grain_amount: 0.0,
            grain_size: 25.0,
            grain_roughness: 50.0,
        }
    }
}

impl Effects {
    /// Every value in range; NaN and infinite values become the default.
    pub fn clamped(&self) -> Self {
        let d = Self::default();
        let t = |v: f32, n: f32| clamp_or(v, limits::TONE, n);
        let p = |v: f32, n: f32| clamp_or(v, limits::PERCENT, n);
        Self {
            vignette_amount: t(self.vignette_amount, d.vignette_amount),
            vignette_midpoint: p(self.vignette_midpoint, d.vignette_midpoint),
            vignette_roundness: t(self.vignette_roundness, d.vignette_roundness),
            vignette_feather: p(self.vignette_feather, d.vignette_feather),
            vignette_highlights: p(self.vignette_highlights, d.vignette_highlights),
            grain_amount: p(self.grain_amount, d.grain_amount),
            grain_size: p(self.grain_size, d.grain_size),
            grain_roughness: p(self.grain_roughness, d.grain_roughness),
        }
    }

    /// Whether the vignette changes anything (only Amount does on its own).
    pub fn vignette_on(&self) -> bool {
        self.vignette_amount != 0.0
    }

    /// Whether grain is added.
    pub fn grain_on(&self) -> bool {
        self.grain_amount != 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_off_and_bad_values_are_fixed() {
        let d = Effects::default();
        assert!(!d.vignette_on() && !d.grain_on());
        let e = Effects {
            vignette_amount: -300.0,
            vignette_feather: f32::NAN,
            grain_amount: 150.0,
            grain_size: -5.0,
            ..d
        }
        .clamped();
        assert_eq!(e.vignette_amount, -100.0);
        assert_eq!(e.vignette_feather, 50.0);
        assert_eq!((e.grain_amount, e.grain_size), (100.0, 0.0));
        assert!(e.vignette_on() && e.grain_on());
    }
}
