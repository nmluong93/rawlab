//! Calibration: the red, green and blue primaries' hue and saturation, folded into the color
//! matrix, and the shadows tint (applied by the Color Grading stage, see
//! [`super::GradeParams::with_shadows_tint`]).

use crate::color::{self, Mat3};
use crate::recipe::Calibration;

/// How far a primary hue slider at 100 moves a primary toward its neighbour (fraction of the
/// neighbour added).
pub const PRIMARY_HUE_REACH: f32 = 0.3;
/// How much a primary saturation slider at 100 scales the primary's distance from gray.
pub const PRIMARY_SATURATION: f32 = 0.6;
/// Oklab chroma the shadows tint at 100 adds where shadows have full weight.
pub const SHADOWS_TINT_CHROMA: f32 = 0.03;
/// Oklab direction of a positive (magenta) shadows tint: hue 330 degrees.
pub const SHADOWS_TINT_DIR: [f32; 2] = [0.866_025_4, -0.5];

/// The matrix, in linear Rec.2020, that moves the primaries as the Calibration sliders ask.
/// Gray stays gray: every row sums to 1. Identity when the primaries are untouched.
pub fn calibration_matrix(c: &Calibration) -> Mat3 {
    if c.primaries_neutral() {
        return color::IDENTITY;
    }
    let luma = color::REC2020_LUMA;
    let mut cols = [[0.0f32; 3]; 3];
    for (k, (hue, sat)) in c.primaries().into_iter().enumerate() {
        // Positive hue moves toward the next primary (red to green, green to blue, blue to
        // red), negative toward the previous one.
        let h = hue / 100.0 * PRIMARY_HUE_REACH;
        let mut p = [0.0f32; 3];
        p[k] = 1.0;
        p[(k + 1) % 3] = h.max(0.0);
        p[(k + 2) % 3] = (-h).max(0.0);
        let gray = p[0] * luma[0] + p[1] * luma[1] + p[2] * luma[2];
        let f = 1.0 + sat / 100.0 * PRIMARY_SATURATION;
        cols[k] = p.map(|v| gray + (v - gray) * f);
    }
    let m: Mat3 = std::array::from_fn(|r| std::array::from_fn(|k| cols[k][r]));
    // Scale the columns so white maps to white.
    let scale = color::invert3(&m).map_or([1.0; 3], |inv| color::mul_vec(&inv, [1.0; 3]));
    std::array::from_fn(|r| std::array::from_fn(|k| m[r][k] * scale[k]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(c: &Calibration, rgb: [f32; 3]) -> [f32; 3] {
        color::mul_vec(&calibration_matrix(c), rgb)
    }

    #[test]
    fn neutral_is_identity_and_gray_stays_gray() {
        assert_eq!(calibration_matrix(&Calibration::default()), color::IDENTITY);
        let c = Calibration {
            red_hue: 80.0,
            green_saturation: -60.0,
            blue_hue: -40.0,
            blue_saturation: 100.0,
            ..Default::default()
        };
        for v in [0.1f32, 0.5, 1.0] {
            let g = apply(&c, [v; 3]);
            for ch in g {
                assert!((ch - v).abs() < 1e-5, "{g:?}");
            }
        }
    }

    #[test]
    fn red_hue_turns_red_toward_yellow_or_magenta() {
        let warm = apply(
            &Calibration {
                red_hue: 100.0,
                ..Default::default()
            },
            [1.0, 0.0, 0.0],
        );
        assert!(warm[1] > warm[2], "toward yellow: {warm:?}");
        let cool = apply(
            &Calibration {
                red_hue: -100.0,
                ..Default::default()
            },
            [1.0, 0.0, 0.0],
        );
        assert!(cool[2] > cool[1], "toward magenta: {cool:?}");
    }

    #[test]
    fn primary_saturation_scales_that_primary() {
        let spread = |c: [f32; 3]| {
            c.iter().cloned().fold(f32::MIN, f32::max) - c.iter().cloned().fold(f32::MAX, f32::min)
        };
        let base = [0.1, 0.6, 0.2];
        let more = apply(
            &Calibration {
                green_saturation: 100.0,
                ..Default::default()
            },
            base,
        );
        let less = apply(
            &Calibration {
                green_saturation: -100.0,
                ..Default::default()
            },
            base,
        );
        assert!(spread(more) > spread(base) && spread(less) < spread(base));
    }
}
