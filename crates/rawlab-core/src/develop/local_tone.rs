//! Local Highlights and Shadows (process version 5): the version 2 bells applied to each
//! pixel's local brightness, read from the edge-aware tone guide ([`crate::local`]), instead of
//! to the pixel itself.
//!
//! The pixel is scaled by the gain the bells give its local brightness, so every pixel of an
//! area moves together and the detail inside it (the ratio between neighbours) is kept.
//! Globally, pulling Highlights also flattens bright midtones and the texture in clouds;
//! locally, the cloud gets darker and keeps its texture. Because the tone guide stops at
//! strong edges, a dark foreground next to a bright sky is not lifted or darkened by it, so
//! there is no halo.

use crate::local::{self, LocalSample};

use super::params::DevelopParams;
use super::pixel::luma;
use super::tone::{TONE_GAMMA, shadows_highlights, tone};

/// Largest brightness change Highlights and Shadows make together, in stops.
const LOCAL_TONE_LIMIT_STOPS: f32 = 3.0;
/// Smallest local brightness used, so black pixels stay finite.
const BASE_FLOOR: f32 = 1e-9;

/// Highlights and Shadows on linear Rec.2020 `rgb` (after exposure). `cam` is the same pixel
/// before white balance, which the guides were built from.
pub fn apply_local_tone(rgb: [f32; 3], cam: [f32; 3], ls: LocalSample, p: &DevelopParams) -> [f32; 3] {
    let y = luma(rgb);
    if y <= 0.0 {
        return rgb;
    }
    let g = local::GUIDE_LUMA;
    let lp = (cam[0] * g[0] + cam[1] * g[1] + cam[2] * g[2])
        .max(local::LOG_FLOOR)
        .log2();
    // The guide holds log2 luminance of camera RGB at exposure 0. The pixel's own ratio of
    // output to camera luminance carries exposure, white balance and color into it.
    let base = (y * (ls.tone_base - lp).exp2()).max(BASE_FLOOR);
    let vb = base.powf(1.0 / TONE_GAMMA);
    let target = shadows_highlights(vb, p.shadows, p.highlights);
    let stops = if target > 0.0 {
        (TONE_GAMMA * (target / vb).log2()).clamp(-LOCAL_TONE_LIMIT_STOPS, LOCAL_TONE_LIMIT_STOPS)
    } else {
        -LOCAL_TONE_LIMIT_STOPS
    };
    let gain = stops.exp2();
    rgb.map(|c| c * gain)
}

/// The tone function as Auto sees it, on perceptual luminance `v` of a whole histogram: from
/// version 5 an area's own brightness is its local brightness, so Highlights and Shadows act
/// like the global bells there.
pub(crate) fn tone_for_histogram(v: f32, p: &DevelopParams) -> f32 {
    if p.process.local_highlights_shadows() {
        tone(shadows_highlights(v, p.shadows, p.highlights), p)
    } else {
        tone(v, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::develop::{develop_pixel, develop_pixel_local, render_cpu};
    use crate::recipe::{CURRENT_PROCESS_VERSION, EditRecipe};
    use crate::synthetic::{flat_frame, pattern_frame};

    fn params(process_version: u32, highlights: f32, shadows: f32) -> DevelopParams {
        let r = EditRecipe {
            process_version,
            highlights,
            shadows,
            ..Default::default()
        };
        DevelopParams::resolve(&flat_frame(2, 2, [0.0; 3]), &r)
    }

    fn lp(cam: [f32; 3]) -> f32 {
        let g = local::GUIDE_LUMA;
        (cam[0] * g[0] + cam[1] * g[1] + cam[2] * g[2]).log2()
    }

    #[test]
    fn from_version_5_highlights_and_shadows_read_the_guides() {
        assert!(params(5, -50.0, 0.0).local_on);
        assert!(params(6, -50.0, 0.0).local_on);
        assert!(params(5, 0.0, 30.0).local_on);
        assert!(!params(5, 0.0, 0.0).local_on);
        assert!(!params(4, -50.0, 30.0).local_on);
        assert_eq!(CURRENT_PROCESS_VERSION, 6);
    }

    #[test]
    fn in_a_flat_area_local_highlights_and_shadows_match_the_global_ones() {
        // A pixel that is its own local brightness gets what version 4 gave it.
        for cam in [[0.05, 0.06, 0.04], [0.4, 0.45, 0.35], [0.7, 0.8, 0.6]] {
            let ls = LocalSample {
                tone_base: lp(cam),
                ..Default::default()
            };
            for (h, s) in [(-100.0, 0.0), (0.0, 100.0), (60.0, -40.0)] {
                let v5 = develop_pixel_local(cam, ls, &params(5, h, s));
                let v4 = develop_pixel(cam, &params(4, h, s));
                for c in 0..3 {
                    assert!((v5[c] - v4[c]).abs() < 1e-4, "{cam:?} {h} {s}: {v5:?} {v4:?}");
                }
            }
        }
    }

    #[test]
    fn neighbours_in_one_area_move_together_so_detail_is_kept() {
        // Two pixels half a stop apart, in the same bright area.
        let p = params(5, -100.0, 0.0);
        let ls = LocalSample {
            tone_base: 0.36f32.log2(),
            ..Default::default()
        };
        let a = apply_local_tone([0.3; 3], [0.3; 3], ls, &p);
        let b = apply_local_tone([0.42; 3], [0.42; 3], ls, &p);
        assert!(a[1] < 0.25, "the bright area gets darker: {a:?}");
        assert!(
            ((b[1] / a[1]) - 0.42 / 0.3).abs() < 1e-4,
            "and keeps its contrast"
        );
        // Version 4 squeezes the same two pixels closer together.
        let g = |v: f32| shadows_highlights(v.powf(1.0 / TONE_GAMMA), 0.0, -1.0).powf(TONE_GAMMA);
        assert!(g(0.42) / g(0.3) < 0.42 / 0.3 - 0.05, "{}", g(0.42) / g(0.3));
    }

    #[test]
    fn highlights_and_shadows_at_zero_change_nothing() {
        let ls = LocalSample {
            tone_base: -1.0,
            ..Default::default()
        };
        let rgb = [0.3, 0.2, 0.1];
        assert_eq!(
            apply_local_tone(rgb, [0.25, 0.2, 0.1], ls, &params(5, 0.0, 0.0)),
            rgb
        );
    }

    #[test]
    fn no_halo_along_a_strong_edge() {
        // Dark left half, bright textured right half.
        let f = pattern_frame(128, 32, |x, y| {
            if x < 64 {
                [0.02; 3]
            } else {
                [if (x + y).is_multiple_of(2) { 0.55 } else { 0.65 }; 3]
            }
        });
        let render = |highlights, shadows| {
            render_cpu(
                &f,
                &EditRecipe {
                    highlights,
                    shadows,
                    ..Default::default()
                },
            )
        };
        let base = render(0.0, 0.0);
        let at = |img: &crate::develop::Rgb8Image, x: u32| {
            img.pixels[((16 * img.width + x) * 3 + 1) as usize] as i32
        };
        // Highlights darken the bright side and leave the dark pixels by the edge alone.
        let pulled = render(-100.0, 0.0);
        assert!(
            at(&pulled, 100) < at(&base, 100) - 10,
            "{} {}",
            at(&pulled, 100),
            at(&base, 100)
        );
        assert!(
            (at(&pulled, 63) - at(&base, 63)).abs() <= 1,
            "{} {}",
            at(&pulled, 63),
            at(&base, 63)
        );
        // Shadows lift the dark side and leave the bright pixels by the edge alone.
        let lifted = render(0.0, 100.0);
        assert!(
            at(&lifted, 20) > at(&base, 20) + 10,
            "{} {}",
            at(&lifted, 20),
            at(&base, 20)
        );
        assert!(
            (at(&lifted, 64) - at(&base, 64)).abs() <= 1,
            "{} {}",
            at(&lifted, 64),
            at(&base, 64)
        );
    }
}
