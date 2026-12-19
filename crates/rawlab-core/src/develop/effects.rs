//! Effects: post-crop vignetting and grain, the last steps on display-referred linear output
//! RGB (sRGB, or an export's wider space).
//! Both are placed by the pixel's position in the cropped picture, so they follow the crop.

use crate::recipe::{Crop, Effects};

use super::geometry::{self, Affine};
use super::smoothstep;

/// Grain size 0..100 maps to a noise cell of 1..4 output pixels.
const GRAIN_CELL_MIN: f32 = 1.0;
const GRAIN_CELL_RANGE: f32 = 3.0;
/// Grain amount 100 changes brightness by up to this many stops.
const GRAIN_STOPS: f32 = 0.5;
/// Luma above which Highlights starts sparing bright areas from a dark vignette.
const VIGNETTE_HIGHLIGHT_START: f32 = 0.5;
/// Luminance weights of linear sRGB, the default output.
pub(crate) const SRGB_LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Effects resolved for one photo and crop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectsParams {
    /// Vignette amount -1..1; where the falloff starts and how wide it is (in the shape's
    /// distance, 1 at the middle of an edge for the ellipse); roundness -1..1.
    pub vignette: [f32; 4],
    /// Highlights 0..1, crop aspect (width / height), vignette on, grain on (0/1).
    pub vignette_b: [f32; 4],
    /// Upright-photo 0..1 to cropped-picture 0..1.
    pub crop_from_display: Affine,
    /// Grain amount (stops), noise cell (output pixels), roughness 0..1, unused.
    pub grain: [f32; 4],
    /// Full-resolution size of the cropped picture, so grain is sized in output pixels.
    pub output_size: [f32; 2],
    /// Luminance weights of the output space, for Highlights (`SRGB_LUMA` unless an export
    /// renders in a wider space).
    pub luma: [f32; 3],
}

impl EffectsParams {
    pub fn resolve(e: &Effects, crop: &Crop, display: (u32, u32)) -> Self {
        let to_display = geometry::crop_to_display(crop, display);
        let (w, h) = geometry::crop_output_size(crop, display);
        Self {
            vignette: [
                e.vignette_amount / 100.0,
                0.2 + 0.9 * e.vignette_midpoint / 100.0,
                0.05 + 0.95 * e.vignette_feather / 100.0,
                e.vignette_roundness / 100.0,
            ],
            vignette_b: [
                e.vignette_highlights / 100.0,
                w.max(1) as f32 / h.max(1) as f32,
                e.vignette_on() as u32 as f32,
                e.grain_on() as u32 as f32,
            ],
            crop_from_display: geometry::invert(&to_display).unwrap_or(geometry::IDENTITY),
            grain: [
                e.grain_amount / 100.0 * GRAIN_STOPS,
                GRAIN_CELL_MIN + GRAIN_CELL_RANGE * e.grain_size / 100.0,
                e.grain_roughness / 100.0,
                0.0,
            ],
            output_size: [w as f32, h as f32],
            luma: SRGB_LUMA,
        }
    }

    /// The grain amount (stops) for a render where one pixel spans `footprint` output pixels.
    /// A smaller render sees the average of several grain cells, which varies less, so the
    /// amount falls with the footprint once it is larger than a cell. Export and 1:1 (footprint
    /// 1 or less) get the full amount.
    pub fn grain_amount_at(&self, footprint: f32) -> f32 {
        self.grain[0] * (self.grain[1] / footprint.max(1.0)).min(1.0)
    }

    /// Whether either effect is on, so the stage runs.
    pub fn on(&self) -> bool {
        self.vignette_b[2] > 0.5 || self.vignette_b[3] > 0.5
    }
}

/// How far from the centre `(x, y)` (-1..1 across the crop) is, in the vignette's shape:
/// an ellipse fitting the crop at roundness 0, a circle at +1, a rounded rectangle at -1.
pub fn vignette_distance(x: f32, y: f32, roundness: f32, aspect: f32) -> f32 {
    if roundness >= 0.0 {
        let ellipse = (x * x + y * y).sqrt();
        let circle = ((x * aspect) * (x * aspect) + y * y).sqrt() / aspect.max(1.0);
        ellipse + (circle - ellipse) * roundness
    } else {
        let p = 2.0 - 6.0 * roundness;
        (x.abs().powf(p) + y.abs().powf(p)).powf(1.0 / p)
    }
}

/// Post-crop vignetting at cropped-picture point `c` (0..1).
pub fn apply_vignette(rgb: [f32; 3], c: [f32; 2], e: &EffectsParams) -> [f32; 3] {
    let [amount, inner, width, roundness] = e.vignette;
    let d = vignette_distance(2.0 * c[0] - 1.0, 2.0 * c[1] - 1.0, roundness, e.vignette_b[1]);
    let t = smoothstep(inner, inner + width, d);
    if amount < 0.0 {
        let luma = rgb[0] * e.luma[0] + rgb[1] * e.luma[1] + rgb[2] * e.luma[2];
        let spare = 1.0 - e.vignette_b[0] * smoothstep(VIGNETTE_HIGHLIGHT_START, 1.0, luma);
        rgb.map(|v| v * (1.0 + amount * t * spare))
    } else {
        rgb.map(|v| v + (1.0 - v) * amount * t)
    }
}

/// PCG hash of one 32-bit word. The shader uses the same integer steps, so both agree exactly.
fn pcg(v: u32) -> u32 {
    let s = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

/// A random value -1..1 for lattice point `(x, y)`.
fn lattice(x: i32, y: i32, seed: u32) -> f32 {
    let h = pcg((x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ seed);
    (h >> 8) as f32 / 16_777_216.0 * 2.0 - 1.0
}

/// Smooth value noise, -1..1, continuous in `p`.
pub fn value_noise(p: [f32; 2], seed: u32) -> f32 {
    let (fx, fy) = (p[0].floor(), p[1].floor());
    let (ix, iy) = (fx as i32, fy as i32);
    let fade = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (fade(p[0] - fx), fade(p[1] - fy));
    let a = lattice(ix, iy, seed);
    let b = lattice(ix + 1, iy, seed);
    let c = lattice(ix, iy + 1, seed);
    let d = lattice(ix + 1, iy + 1, seed);
    let top = a + (b - a) * u;
    let bottom = c + (d - c) * u;
    top + (bottom - top) * v
}

/// The grain at cropped-picture point `c`: -1..1. Roughness mixes in a finer octave.
pub fn grain_noise(c: [f32; 2], e: &EffectsParams) -> f32 {
    let cell = e.grain[1];
    let p = [c[0] * e.output_size[0] / cell, c[1] * e.output_size[1] / cell];
    let coarse = value_noise(p, 0x2f6b_1d3a);
    let fine = value_noise([p[0] * 2.0 + 0.5, p[1] * 2.0 + 0.5], 0x9e37_79b9);
    let r = e.grain[2] * 0.5;
    coarse + (fine - coarse) * r
}

/// Both effects on one display-referred linear sRGB pixel at upright-photo point `disp`.
pub fn apply_effects(rgb: [f32; 3], disp: [f32; 2], e: &EffectsParams) -> [f32; 3] {
    let c = geometry::apply(&e.crop_from_display, disp[0], disp[1]);
    let mut out = rgb;
    if e.vignette_b[2] > 0.5 {
        out = apply_vignette(out, c, e);
    }
    if e.vignette_b[3] > 0.5 {
        let g = (grain_noise(c, e) * e.grain[0]).exp2();
        out = out.map(|v| v * g);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(e: Effects) -> EffectsParams {
        EffectsParams::resolve(&e, &Crop::default(), (300, 200))
    }

    #[test]
    fn default_effects_are_off() {
        assert!(!params(Effects::default()).on());
    }

    #[test]
    fn a_dark_vignette_darkens_corners_and_leaves_the_centre() {
        let e = params(Effects {
            vignette_amount: -100.0,
            ..Default::default()
        });
        let centre = apply_effects([0.5; 3], [0.5, 0.5], &e);
        let corner = apply_effects([0.5; 3], [0.0, 0.0], &e);
        assert_eq!(centre, [0.5; 3]);
        assert!(corner[0] < 0.1, "{corner:?}");
        let light = params(Effects {
            vignette_amount: 100.0,
            ..Default::default()
        });
        assert!(apply_effects([0.5; 3], [0.0, 0.0], &light)[0] > 0.9);
    }

    #[test]
    fn highlights_spare_bright_corners() {
        let base = Effects {
            vignette_amount: -100.0,
            ..Default::default()
        };
        let spared = params(Effects {
            vignette_highlights: 100.0,
            ..base
        });
        let bright = |e: &EffectsParams| apply_effects([0.95; 3], [0.0, 0.0], e)[0];
        assert!(bright(&spared) > bright(&params(base)) + 0.3);
    }

    #[test]
    fn roundness_shapes_the_falloff() {
        // On the long edge's middle the ellipse and circle agree; on the short edge the circle
        // is nearer the centre.
        let a = 1.5;
        assert!((vignette_distance(1.0, 0.0, 0.0, a) - 1.0).abs() < 1e-6);
        assert!((vignette_distance(1.0, 0.0, 1.0, a) - 1.0).abs() < 1e-6);
        assert!(vignette_distance(0.0, 1.0, 1.0, a) < 1.0);
        // A rounded rectangle reaches its corner later than an ellipse does.
        assert!(vignette_distance(0.9, 0.9, -1.0, a) < vignette_distance(0.9, 0.9, 0.0, a));
    }

    #[test]
    fn the_vignette_follows_the_crop() {
        let crop = Crop {
            left: 0.5,
            ..Default::default()
        };
        let e = EffectsParams::resolve(
            &Effects {
                vignette_amount: -100.0,
                ..Default::default()
            },
            &crop,
            (300, 200),
        );
        // The middle of the cropped picture (three quarters across the photo) is untouched.
        assert_eq!(apply_effects([0.5; 3], [0.75, 0.5], &e), [0.5; 3]);
        assert!(apply_effects([0.5; 3], [0.5, 0.0], &e)[0] < 0.1);
    }

    #[test]
    fn small_previews_get_weaker_grain() {
        let e = params(Effects {
            grain_amount: 100.0,
            grain_size: 0.0,
            ..Default::default()
        });
        assert_eq!(e.grain_amount_at(1.0), e.grain[0]);
        assert_eq!(e.grain_amount_at(0.5), e.grain[0]);
        assert!((e.grain_amount_at(4.0) - e.grain[0] / 4.0).abs() < 1e-6);
    }

    #[test]
    fn grain_is_continuous_varied_and_centred() {
        let e = params(Effects {
            grain_amount: 100.0,
            ..Default::default()
        });
        let mut sum = 0.0;
        let mut spread = 0.0f32;
        for i in 0..400 {
            let c = [(i % 20) as f32 / 20.0 + 0.01, (i / 20) as f32 / 20.0 + 0.01];
            let n = grain_noise(c, &e);
            assert!((-1.0..=1.0).contains(&n));
            sum += n;
            spread = spread.max(n.abs());
            let near = grain_noise([c[0] + 1e-5, c[1]], &e);
            assert!((n - near).abs() < 0.01, "continuous");
        }
        assert!((sum / 400.0).abs() < 0.1, "about zero on average");
        assert!(spread > 0.3, "varies");
        let g = apply_effects([0.5; 3], [0.3, 0.3], &e);
        assert!(g[0] == g[1] && g[1] == g[2], "grain keeps the color");
    }
}
