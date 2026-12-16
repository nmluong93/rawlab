//! Color Grading: tint and brighten shadows, midtones and highlights separately, in Oklab,
//! after the color mixer. Calibration's shadows tint runs here too.

use crate::color;
use crate::recipe::ColorGrading;

use super::calibration::{SHADOWS_TINT_CHROMA, SHADOWS_TINT_DIR};
use super::smoothstep;

/// Oklab chroma a wheel at saturation 100 adds.
pub const GRADE_CHROMA: f32 = 0.08;
/// Oklab lightness a wheel at luminance +100 adds where its range has full weight.
pub const GRADE_LUMINANCE: f32 = 0.15;
/// Below this Oklab lightness the tint fades out, so black stays black.
const GRADE_BLACK_FADE: f32 = 0.1;
/// Oklab lightness where Calibration's shadows tint has faded out.
const SHADOWS_TINT_REACH: f32 = 0.5;

/// Color Grading resolved into Oklab offsets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradeParams {
    /// Per wheel (shadows, midtones, highlights, global): Oklab a and b offsets, lightness
    /// offset, unused. The hue's sine and cosine are taken here, once, so the shader needs none.
    pub wheels: [[f32; 4]; 4],
    /// Oklab lightness where shadows end and highlights begin (moved by Balance), 0.15..0.85.
    pub pivot: f32,
    /// How far each outer range reaches into the middle (Blending), 0.25..0.75 of the
    /// remapped lightness.
    pub reach: f32,
    /// Calibration's shadows tint: Oklab a and b offsets where shadows have full weight.
    pub shadows_tint: [f32; 2],
    /// False when no wheel and no shadows tint is set: the stage is skipped.
    pub on: bool,
}

impl Default for GradeParams {
    fn default() -> Self {
        Self::resolve(&ColorGrading::default())
    }
}

impl GradeParams {
    /// Resolve the (clamped) panel settings.
    pub fn resolve(g: &ColorGrading) -> Self {
        let wheels = g.wheels().map(|w| {
            let (sin, cos) = w.hue.to_radians().sin_cos();
            let chroma = w.saturation / 100.0 * GRADE_CHROMA;
            [
                chroma * cos,
                chroma * sin,
                w.luminance / 100.0 * GRADE_LUMINANCE,
                0.0,
            ]
        });
        Self {
            wheels,
            pivot: 0.5 - 0.35 * g.balance / 100.0,
            reach: 0.25 + 0.5 * g.blending / 100.0,
            shadows_tint: [0.0; 2],
            on: !g.is_neutral(),
        }
    }

    /// Add Calibration's shadows tint, -100 (green) .. +100 (magenta).
    pub fn with_shadows_tint(mut self, tint: f32) -> Self {
        let k = tint / 100.0 * SHADOWS_TINT_CHROMA;
        self.shadows_tint = SHADOWS_TINT_DIR.map(|d| d * k);
        self.on |= tint != 0.0;
        self
    }
}

/// Weights of the shadow, midtone and highlight wheels at Oklab lightness `l`. They sum to 1.
pub fn grade_weights(l: f32, pivot: f32, reach: f32) -> [f32; 3] {
    // Remap so the pivot lands at 0.5.
    let l = l.clamp(0.0, 1.0);
    let t = if l < pivot {
        0.5 * l / pivot
    } else {
        0.5 + 0.5 * (l - pivot) / (1.0 - pivot)
    };
    let shadows = 1.0 - smoothstep(0.0, reach, t);
    let highlights = smoothstep(1.0 - reach, 1.0, t);
    [shadows, (1.0 - shadows - highlights).max(0.0), highlights]
}

/// Color Grading on one linear sRGB pixel.
pub fn apply_grade(rgb: [f32; 3], g: &GradeParams) -> [f32; 3] {
    let [l, a, b] = color::srgb_to_oklab(rgb);
    let w = grade_weights(l, g.pivot, g.reach);
    let mut d = g.wheels[3];
    for (k, wk) in w.iter().enumerate() {
        for c in 0..3 {
            d[c] += wk * g.wheels[k][c];
        }
    }
    let shadows = 1.0 - smoothstep(0.0, SHADOWS_TINT_REACH, l);
    d[0] += shadows * g.shadows_tint[0];
    d[1] += shadows * g.shadows_tint[1];
    let l2 = (l + d[2]).max(0.0);
    let fade = smoothstep(0.0, GRADE_BLACK_FADE, l2);
    color::oklab_to_srgb([l2, a + d[0] * fade, b + d[1] * fade])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::GradeWheel;

    #[test]
    fn weights_sum_to_one_and_follow_balance_and_blending() {
        for &(pivot, reach) in &[(0.5, 0.5), (0.15, 0.25), (0.85, 0.75)] {
            for i in 0..=20 {
                let w = grade_weights(i as f32 / 20.0, pivot, reach);
                assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6, "{w:?}");
                assert!(w.iter().all(|&x| x >= 0.0));
            }
        }
        assert_eq!(grade_weights(0.0, 0.5, 0.5), [1.0, 0.0, 0.0]);
        assert_eq!(grade_weights(1.0, 0.5, 0.5), [0.0, 0.0, 1.0]);
        assert_eq!(grade_weights(0.5, 0.5, 0.5), [0.0, 1.0, 0.0]);
        // Positive balance moves the pivot down, so a mid pixel counts more as highlight.
        let low = GradeParams::resolve(&ColorGrading {
            balance: 100.0,
            ..Default::default()
        });
        assert!(grade_weights(0.45, low.pivot, low.reach)[2] > grade_weights(0.45, 0.5, 0.5)[2]);
    }

    #[test]
    fn neutral_settings_are_off_and_change_nothing() {
        let g = GradeParams::default();
        assert!(!g.on);
        let px = [0.2, 0.4, 0.6];
        let out = apply_grade(px, &g);
        for c in 0..3 {
            assert!((out[c] - px[c]).abs() < 1e-5);
        }
    }

    #[test]
    fn shadow_tint_colors_shadows_and_spares_highlights() {
        // An orange shadow wheel.
        let g = GradeParams::resolve(&ColorGrading {
            shadows: GradeWheel {
                hue: 50.0,
                saturation: 100.0,
                luminance: 0.0,
            },
            ..Default::default()
        });
        assert!(g.on);
        let dark = apply_grade([0.03; 3], &g);
        assert!(dark[0] > dark[2] + 0.005, "dark gray turns warm: {dark:?}");
        let bright = apply_grade([0.9; 3], &g);
        assert!(
            (bright[0] - bright[2]).abs() < 1e-3,
            "white stays neutral: {bright:?}"
        );
        assert_eq!(apply_grade([0.0; 3], &g), [0.0; 3], "black stays black");
    }

    #[test]
    fn shadows_tint_turns_shadows_magenta_or_green_and_spares_highlights() {
        let magenta = GradeParams::default().with_shadows_tint(100.0);
        assert!(magenta.on);
        let dark = apply_grade([0.03; 3], &magenta);
        assert!(dark[0] > dark[1] && dark[2] > dark[1], "magenta: {dark:?}");
        let green = apply_grade([0.03; 3], &GradeParams::default().with_shadows_tint(-100.0));
        assert!(green[1] > green[0] && green[1] > green[2], "green: {green:?}");
        let bright = apply_grade([0.9; 3], &magenta);
        assert!(
            (bright[0] - bright[1]).abs() < 1e-4,
            "highlights untouched: {bright:?}"
        );
        assert!(!GradeParams::default().with_shadows_tint(0.0).on);
    }

    #[test]
    fn global_luminance_brightens_everything() {
        let g = GradeParams::resolve(&ColorGrading {
            global: GradeWheel {
                luminance: 50.0,
                ..Default::default()
            },
            ..Default::default()
        });
        for v in [0.05, 0.2, 0.6] {
            assert!(apply_grade([v; 3], &g)[1] > v);
        }
    }
}
