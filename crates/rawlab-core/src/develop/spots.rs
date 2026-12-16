//! Spot removal, CPU reference: how much each spot covers a point, and the healed or cloned
//! camera-RGB value there. `develop.wgsl` has the same functions (`spot_weight`,
//! `apply_spots`); the GPU reads [`SpotParams::rows`] after the brush dabs in the same buffer.
//!
//! Healing copies the source's texture and matches its brightness and color to the spot's
//! surroundings: [`RING_POINTS`] samples on a ring just outside the spot and the same ring
//! around the source give a per-channel ratio, blended over the spot by distance to each ring
//! point (a smooth membrane, so the edge matches all the way around without a seam).

use crate::recipe::{Spot, SpotMode};

use super::masks::soft_disc;

/// Samples on the ring around a spot and its source.
pub const RING_POINTS: usize = 16;
/// The ring's radius, in spot radii: just outside the soft edge.
pub const RING_SCALE: f32 = 1.1;
/// Keeps a ring point's weight finite at the ring itself, in ring radii.
const RING_SOFTEN: f32 = 0.1;
/// Most a heal changes a channel's brightness, either way.
pub const HEAL_RATIO_LIMIT: f32 = 4.0;
const HEAL_EPS: f32 = 1e-5;

/// The spots resolved for the pipeline, two rows each.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpotParams {
    /// Width over height of the upright photo.
    pub aspect: f32,
    /// Per spot: (x, y, source x, source y), (radius in photo heights, feather, opacity,
    /// mode: 0 heal, 1 clone).
    pub rows: Vec<[[f32; 4]; 2]>,
}

impl SpotParams {
    /// Resolve `spots` (already clamped) for an upright photo of `display` pixels. Spots that
    /// change nothing are left out.
    pub fn resolve(spots: &[Spot], display: (u32, u32)) -> Self {
        let aspect = display.0.max(1) as f32 / display.1.max(1) as f32;
        let rows = spots
            .iter()
            .filter(|s| s.opacity > 0.0 && s.at != s.source)
            .map(|s| {
                let mode = match s.mode {
                    SpotMode::Heal => 0.0,
                    SpotMode::Clone => 1.0,
                };
                [
                    [s.at[0], s.at[1], s.source[0], s.source[1]],
                    [s.radius, s.feather, s.opacity, mode],
                ]
            })
            .collect();
        Self { aspect, rows }
    }

    /// True when any spot changes the picture.
    pub fn on(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The camera-RGB value at `disp` (a point of the upright photo) after every spot, in
    /// order. `cam` is the value there without spots; `full` reads the value at another point
    /// as the pipeline would (with sharpening and noise reduction), `ring` a smoothed value
    /// for matching brightness. Both return values with lens vignetting applied, which this
    /// divides back out by `gain`, the vignetting at `disp`.
    pub fn apply(
        &self,
        disp: [f32; 2],
        cam: [f32; 3],
        gain: f32,
        full: impl Fn([f32; 2]) -> [f32; 3],
        ring: impl Fn([f32; 2]) -> [f32; 3],
    ) -> [f32; 3] {
        let mut out = cam;
        for r in &self.rows {
            let w = spot_weight(r, disp, self.aspect);
            if w <= 0.0 {
                continue;
            }
            let off = [r[0][2] - r[0][0], r[0][3] - r[0][1]];
            let src = full([disp[0] + off[0], disp[1] + off[1]]);
            let ratio = if r[1][3] < 0.5 {
                heal_ratio(r, disp, self.aspect, &ring)
            } else {
                [1.0; 3]
            };
            let g = gain.max(1e-6);
            for c in 0..3 {
                let moved = src[c] * ratio[c] / g;
                out[c] += (moved - out[c]) * w;
            }
        }
        out
    }
}

/// How much the spot in `r` covers `disp`, 0..1 (its opacity at most).
pub fn spot_weight(r: &[[f32; 4]; 2], disp: [f32; 2], aspect: f32) -> f32 {
    let d = [(disp[0] - r[0][0]) * aspect, disp[1] - r[0][1]];
    let dist = d[0].hypot(d[1]);
    if dist >= r[1][0] {
        return 0.0;
    }
    soft_disc(dist, r[1][0], r[1][1]) * r[1][2]
}

/// The ring point `j` of a circle at `centre` (photo coordinates) with radius `radius` (photo
/// heights).
pub fn ring_point(centre: [f32; 2], radius: f32, aspect: f32, j: usize) -> [f32; 2] {
    let a = j as f32 * std::f32::consts::TAU / RING_POINTS as f32;
    [
        centre[0] + a.cos() * radius / aspect,
        centre[1] + a.sin() * radius,
    ]
}

/// Per-channel brightness ratio of the spot's surroundings to the source's, at `disp`.
fn heal_ratio(
    r: &[[f32; 4]; 2],
    disp: [f32; 2],
    aspect: f32,
    ring: &impl Fn([f32; 2]) -> [f32; 3],
) -> [f32; 3] {
    let at = [r[0][0], r[0][1]];
    let source = [r[0][2], r[0][3]];
    let radius = r[1][0] * RING_SCALE;
    let soften = (RING_SOFTEN * radius).powi(2);
    let mut dst = [0.0f32; 3];
    let mut src = [0.0f32; 3];
    for j in 0..RING_POINTS {
        let p = ring_point(at, radius, aspect, j);
        let q = ring_point(source, radius, aspect, j);
        let d = [(disp[0] - p[0]) * aspect, disp[1] - p[1]];
        let w = 1.0 / (d[0] * d[0] + d[1] * d[1] + soften);
        let (a, b) = (ring(p), ring(q));
        for c in 0..3 {
            dst[c] += w * a[c];
            src[c] += w * b[c];
        }
    }
    std::array::from_fn(|c| {
        ((dst[c] + HEAL_EPS) / (src[c] + HEAL_EPS)).clamp(1.0 / HEAL_RATIO_LIMIT, HEAL_RATIO_LIMIT)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(mode: SpotMode) -> Spot {
        Spot {
            mode,
            at: [0.3, 0.5],
            source: [0.7, 0.5],
            radius: 0.1,
            feather: 0.0,
            opacity: 1.0,
        }
    }

    /// A picture that is 0.2 left of x = 0.5 and 0.4 right of it, with a dark dot at (0.3, 0.5).
    fn picture(p: [f32; 2]) -> [f32; 3] {
        let dot = ((p[0] - 0.3).hypot(p[1] - 0.5) < 0.03) as u8 as f32;
        let v = if p[0] < 0.5 { 0.2 } else { 0.4 } * (1.0 - 0.9 * dot);
        [v, v * 0.5, v * 0.25]
    }

    #[test]
    fn neutral_spots_are_left_out() {
        let mut same = spot(SpotMode::Heal);
        same.source = same.at;
        let mut clear = spot(SpotMode::Heal);
        clear.opacity = 0.0;
        assert!(!SpotParams::resolve(&[same, clear], (100, 100)).on());
        assert!(SpotParams::resolve(&[spot(SpotMode::Heal)], (100, 100)).on());
    }

    #[test]
    fn a_spot_covers_its_disc_and_nothing_outside() {
        let p = SpotParams::resolve(&[spot(SpotMode::Clone)], (100, 100));
        let r = &p.rows[0];
        assert_eq!(spot_weight(r, [0.3, 0.5], 1.0), 1.0);
        assert_eq!(spot_weight(r, [0.45, 0.5], 1.0), 0.0);
        // On a 2:1 photo the circle is round in pixels: half as wide in x.
        let wide = SpotParams::resolve(&[spot(SpotMode::Clone)], (200, 100));
        assert_eq!(spot_weight(&wide.rows[0], [0.37, 0.5], 2.0), 0.0);
        assert!(spot_weight(&wide.rows[0], [0.34, 0.5], 2.0) > 0.0);
    }

    #[test]
    fn clone_copies_the_source_and_heal_matches_the_surroundings() {
        let at = [0.3, 0.5];
        let clone = SpotParams::resolve(&[spot(SpotMode::Clone)], (100, 100));
        let out = clone.apply(at, picture(at), 1.0, picture, picture);
        assert_eq!(
            out,
            picture([0.7, 0.5]),
            "clone brings the brighter source as it is"
        );
        let heal = SpotParams::resolve(&[spot(SpotMode::Heal)], (100, 100));
        let out = heal.apply(at, picture(at), 1.0, picture, picture);
        let around = picture([0.3, 0.6]);
        for c in 0..3 {
            assert!((out[c] - around[c]).abs() < 1e-4, "{out:?} vs {around:?}");
        }
    }

    #[test]
    fn heal_removes_vignetting_differences_and_outside_stays_put() {
        let heal = SpotParams::resolve(&[spot(SpotMode::Heal)], (100, 100));
        let outside = [0.1, 0.1];
        assert_eq!(heal.apply(outside, [0.5; 3], 1.0, picture, picture), [0.5; 3]);
        // With a gain of 2 at the spot (vignetting), the result is divided back out.
        let flat = |_: [f32; 2]| [0.4f32; 3];
        let out = heal.apply([0.3, 0.5], [0.2; 3], 2.0, flat, flat);
        assert!((out[0] - 0.2).abs() < 1e-5, "{out:?}");
    }
}
