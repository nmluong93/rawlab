//! Spot removal: circles that cover a blemish or a dust spot with pixels from somewhere else
//! in the photo, healed (blended into their surroundings) or cloned (copied as they are).

use serde::{Deserialize, Serialize};

use super::clamp_or;

/// Most spots a photo keeps; a recipe with more drops the newest.
pub const MAX_SPOTS: usize = 256;

/// Spot limits, shared by the UI and by [`clamp_spots`].
pub mod spot_limits {
    /// Radius, in photo heights.
    pub const RADIUS: (f32, f32) = (0.002, 0.25);
    /// Feather and opacity, 0..1.
    pub const FRACTION: (f32, f32) = (0.0, 1.0);
}

/// How a spot takes its pixels from its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SpotMode {
    /// Texture from the source, brightness and color matched to the spot's surroundings.
    #[default]
    Heal,
    /// The source copied as it is.
    Clone,
}

/// One spot. Positions are points of the upright photo (0..1 on each axis, before the crop),
/// so a spot stays on its blemish when the crop changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spot {
    pub mode: SpotMode,
    /// Centre of the area to cover.
    pub at: [f32; 2],
    /// Centre of the area its pixels come from.
    pub source: [f32; 2],
    /// Radius in photo heights.
    pub radius: f32,
    /// Soft edge, 0 (hard) to 1 (soft all the way to the centre).
    pub feather: f32,
    /// 0 (no effect) to 1.
    pub opacity: f32,
}

impl Default for Spot {
    fn default() -> Self {
        Self {
            mode: SpotMode::Heal,
            at: [0.5, 0.5],
            source: [0.6, 0.5],
            radius: 0.02,
            feather: 0.5,
            opacity: 1.0,
        }
    }
}

impl Spot {
    /// A copy with every value in range. Positions stay on (or just around) the photo.
    pub fn clamped(&self) -> Self {
        let pos = |p: [f32; 2], n: [f32; 2]| {
            [
                clamp_or(p[0], (-0.5, 1.5), n[0]),
                clamp_or(p[1], (-0.5, 1.5), n[1]),
            ]
        };
        let f = |v: f32, n: f32| clamp_or(v, spot_limits::FRACTION, n);
        let d = Spot::default();
        Self {
            mode: self.mode,
            at: pos(self.at, d.at),
            source: pos(self.source, d.source),
            radius: clamp_or(self.radius, spot_limits::RADIUS, d.radius),
            feather: f(self.feather, d.feather),
            opacity: f(self.opacity, d.opacity),
        }
    }
}

/// `spots` within the limits: at most [`MAX_SPOTS`] (the newest dropped), every value in range.
pub fn clamp_spots(spots: &[Spot]) -> Vec<Spot> {
    spots.iter().take(MAX_SPOTS).map(Spot::clamped).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_are_clamped_and_capped() {
        let wild = Spot {
            mode: SpotMode::Clone,
            at: [f32::NAN, 9.0],
            source: [-3.0, 0.25],
            radius: 5.0,
            feather: -1.0,
            opacity: f32::INFINITY,
        };
        let c = wild.clamped();
        assert_eq!(c.mode, SpotMode::Clone);
        assert_eq!(c.at, [0.5, 1.5]);
        assert_eq!(c.source, [-0.5, 0.25]);
        assert_eq!(c.radius, spot_limits::RADIUS.1);
        assert_eq!(c.feather, 0.0);
        assert_eq!(c.opacity, 1.0);
        let many = vec![Spot::default(); MAX_SPOTS + 5];
        assert_eq!(clamp_spots(&many).len(), MAX_SPOTS);
    }

    #[test]
    fn a_spot_reads_from_json_with_defaults_for_missing_fields() {
        let s: Spot = serde_json::from_str(r#"{"at":[0.1,0.2],"source":[0.3,0.4]}"#).unwrap();
        assert_eq!(s.at, [0.1, 0.2]);
        assert_eq!(s.mode, SpotMode::Heal);
        assert_eq!(s.radius, Spot::default().radius);
    }
}
