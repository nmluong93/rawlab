//! The Detail panel's math: noise reduction and capture sharpening, both on demosaiced camera
//! RGB before white balance. Each pixel reads a small neighbourhood of the cached base image
//! (5x5 taps for noise reduction, 9 for sharpening), so no extra full-size texture is needed
//! (a 24 MP half-float intermediate would cost about 190 MB on an 16 GB machine).
//!
//! From process version 6 noise reduction has a second, coarser scale. Luminance also smooths
//! over 3x3 taps two pixels apart. Color also pulls each pixel's chroma toward the chroma
//! guide (`crate::local`, blurred over about 10 px of a 24 MP photo, built once per photo),
//! where the two are alike: that evens out the larger color blotches of high ISO, while a
//! real color edge differs from the blurred chroma and is kept.
//!
//! Must match `apply_detail` in `rawlab-gpu/src/shaders/develop.wgsl`.

use crate::recipe::{NoiseReduction, Sharpening};

/// Luma weights for detail decisions (cheap, white-balance independent enough for masks).
const LUMA: [f32; 3] = [0.25, 0.5, 0.25];
/// Strength of sharpening at Amount 100.
const SHARPEN_GAIN: f32 = 1.5;
/// Halo limit at Detail 0 and at Detail 100, relative to the local brightness.
const HALO_MIN: f32 = 0.02;
const HALO_MAX: f32 = 0.35;
/// Edge strength (relative gradient) that passes sharpening fully at Masking 100.
const MASK_EDGE: f32 = 0.3;
/// Noise reduction: range of the luminance filter at strength 1, relative to sqrt(luma).
const LUM_SIGMA: f32 = 0.08;
/// Spatial reach of the 5x5 kernel, in taps.
const SPATIAL_SIGMA: f32 = 1.5;
/// Color noise reduction tap spacing at Smoothness 0 and 100.
const COLOR_SPREAD_MIN: f32 = 1.0;
const COLOR_SPREAD_MAX: f32 = 3.0;
/// Chroma difference allowed at Color Detail 0 and 100.
const COLOR_SIGMA_LOOSE: f32 = 1.0;
const COLOR_SIGMA_TIGHT: f32 = 0.08;
const EPS: f32 = 1e-4;
/// Two-scale noise reduction (process version 6): share of the coarse luminance scale at
/// Luminance 100, and of the chroma guide at Color 100 with Smoothness 0 and 100.
const LUM_COARSE: f32 = 0.5;
const CHROMA_COARSE_MIN: f32 = 0.3;
const CHROMA_COARSE_MAX: f32 = 1.0;

/// Detail settings resolved for the pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DetailParams {
    pub sharpen_on: bool,
    /// Amount as a gain on high-pass luma.
    pub sharpen_gain: f32,
    /// Blur radius in pixels.
    pub radius: f32,
    /// Largest high-pass change, relative to brightness.
    pub halo: f32,
    /// Masking 0..1.
    pub masking: f32,
    pub luminance_on: bool,
    /// Luminance strength 0..1.
    pub luminance: f32,
    /// How much of the luminance filter is applied (lower with more Detail), 0..1.
    pub luminance_mix: f32,
    /// Local contrast added back, 0..1.
    pub luminance_contrast: f32,
    pub color_on: bool,
    /// Color strength 0..1.
    pub color: f32,
    /// Allowed chroma difference.
    pub color_sigma: f32,
    /// Tap spacing for color, in pixels.
    pub color_spread: f32,
    /// Two-scale noise reduction (process version 6): how much of the coarse luminance
    /// scale is used, 0..1 (0 before version 6).
    pub luminance_coarse: f32,
    /// How far color moves toward the chroma guide, 0..1 (0 before version 6). Nonzero means
    /// the guides are needed.
    pub color_coarse: f32,
}

impl DetailParams {
    /// `two_scale`: the process version's two-scale noise reduction
    /// (`ProcessVersion::two_scale_noise_reduction`).
    pub fn resolve(s: &Sharpening, n: &NoiseReduction, two_scale: bool) -> Self {
        let lum = n.luminance / 100.0;
        let color = n.color / 100.0;
        let smoothness = n.color_smoothness / 100.0;
        Self {
            sharpen_on: s.amount > 0.0,
            sharpen_gain: s.amount / 100.0 * SHARPEN_GAIN,
            radius: s.radius,
            halo: HALO_MIN + (HALO_MAX - HALO_MIN) * s.detail / 100.0,
            masking: s.masking / 100.0,
            luminance_on: n.luminance > 0.0,
            luminance: lum,
            luminance_mix: lum.sqrt() * (1.0 - 0.6 * n.luminance_detail / 100.0),
            luminance_contrast: n.luminance_contrast / 100.0,
            color_on: n.color > 0.0,
            color: n.color / 100.0,
            color_sigma: COLOR_SIGMA_LOOSE + (COLOR_SIGMA_TIGHT - COLOR_SIGMA_LOOSE) * n.color_detail / 100.0,
            color_spread: COLOR_SPREAD_MIN
                + (COLOR_SPREAD_MAX - COLOR_SPREAD_MIN) * n.color_smoothness / 100.0,
            luminance_coarse: if two_scale { LUM_COARSE * lum } else { 0.0 },
            color_coarse: if two_scale {
                color * (CHROMA_COARSE_MIN + (CHROMA_COARSE_MAX - CHROMA_COARSE_MIN) * smoothness)
            } else {
                0.0
            },
        }
    }

    /// True when any part of the stage does something.
    pub fn on(&self) -> bool {
        self.sharpen_on || self.luminance_on || self.color_on
    }
}

fn luma(c: [f32; 3]) -> f32 {
    LUMA[0] * c[0] + LUMA[1] * c[1] + LUMA[2] * c[2]
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Noise reduction and sharpening for the pixel at `uv` (source 0..1), whose own value is
/// `cam`. `sample` reads the base image at any position; `texel` is one pixel's step in uv.
/// `chroma_guide` is the chroma guide at `uv` (red and blue over luminance), read only when
/// [`DetailParams::color_coarse`] is set.
pub fn apply_detail(
    sample: impl Fn([f32; 2]) -> [f32; 3],
    uv: [f32; 2],
    texel: [f32; 2],
    cam: [f32; 3],
    chroma_guide: [f32; 2],
    d: &DetailParams,
) -> [f32; 3] {
    let at = |dx: f32, dy: f32| sample([uv[0] + dx * texel[0], uv[1] + dy * texel[1]]);
    let centre = at(0.0, 0.0);
    let yc = luma(centre);
    let mut y = yc;
    let mut chroma = None;

    if d.luminance_on {
        let sigma = (d.luminance * d.luminance * LUM_SIGMA * (yc.max(0.0) + 0.001).sqrt()).max(EPS);
        let (mut sum, mut wsum) = (0.0f32, 0.0f32);
        for j in -2..=2 {
            for i in -2..=2 {
                let t = luma(at(i as f32, j as f32));
                let ds = ((i * i + j * j) as f32) / (2.0 * SPATIAL_SIGMA * SPATIAL_SIGMA);
                let dr = (t - yc) * (t - yc) / (2.0 * sigma * sigma);
                let w = (-ds - dr).exp();
                sum += w * t;
                wsum += w;
            }
        }
        let mut smooth = sum / wsum;
        if d.luminance_coarse > 0.0 {
            // The same filter over 3x3 taps two pixels apart.
            let (mut sum, mut wsum) = (0.0f32, 0.0f32);
            for j in -1..=1 {
                for i in -1..=1 {
                    let t = luma(at(2.0 * i as f32, 2.0 * j as f32));
                    let ds = ((i * i + j * j) as f32) / (2.0 * SPATIAL_SIGMA * SPATIAL_SIGMA);
                    let dr = (t - yc) * (t - yc) / (2.0 * sigma * sigma);
                    let w = (-ds - dr).exp();
                    sum += w * t;
                    wsum += w;
                }
            }
            smooth += (sum / wsum - smooth) * d.luminance_coarse;
        }
        y = yc + (smooth - yc) * d.luminance_mix;
        y += (yc - smooth) * d.luminance_contrast * 0.5 * d.luminance;
    }

    if d.color_on && yc > EPS {
        let cc = centre.map(|v| v / yc);
        let mut sum = [0.0f32; 3];
        let mut wsum = 0.0f32;
        for j in -2..=2 {
            for i in -2..=2 {
                let t = at(i as f32 * d.color_spread, j as f32 * d.color_spread);
                let ty = luma(t).max(EPS);
                let tc = t.map(|v| v / ty);
                let diff = (tc[0] - cc[0]).powi(2) + (tc[1] - cc[1]).powi(2) + (tc[2] - cc[2]).powi(2);
                let ds = ((i * i + j * j) as f32) / (2.0 * SPATIAL_SIGMA * SPATIAL_SIGMA);
                let w = (-ds - diff / (2.0 * d.color_sigma * d.color_sigma)).exp();
                for c in 0..3 {
                    sum[c] += w * tc[c];
                }
                wsum += w;
            }
        }
        let mut fine: [f32; 3] = std::array::from_fn(|c| cc[c] + (sum[c] / wsum - cc[c]) * d.color);
        if d.color_coarse > 0.0 {
            // Green follows from red and blue: 1 = LUMA . chroma.
            let [gr, gb] = chroma_guide;
            let g = [gr, (1.0 - LUMA[0] * gr - LUMA[2] * gb) / LUMA[1], gb];
            let diff = (g[0] - fine[0]).powi(2) + (g[1] - fine[1]).powi(2) + (g[2] - fine[2]).powi(2);
            let w = d.color_coarse * (-diff / (2.0 * d.color_sigma * d.color_sigma)).exp();
            fine = std::array::from_fn(|c| fine[c] + (g[c] - fine[c]) * w);
        }
        chroma = Some(fine);
    }

    if d.sharpen_on {
        let r = d.radius;
        let (l, rt, u, dn) = (
            luma(at(-r, 0.0)),
            luma(at(r, 0.0)),
            luma(at(0.0, -r)),
            luma(at(0.0, r)),
        );
        let diag = luma(at(-r, -r)) + luma(at(r, -r)) + luma(at(-r, r)) + luma(at(r, r));
        let blur = (4.0 * yc + 2.0 * (l + rt + u + dn) + diag) / 16.0;
        let limit = d.halo * (yc.max(0.0) + 0.05);
        let high = (yc - blur).clamp(-limit, limit);
        let mask = if d.masking > 0.0 {
            let edge = ((rt - l).abs() + (dn - u).abs()) / (yc.max(0.0) + 0.05);
            let m = d.masking * MASK_EDGE;
            smoothstep(m * 0.5, m, edge)
        } else {
            1.0
        };
        y += d.sharpen_gain * high * mask;
    }

    let y = y.max(0.0);
    match chroma {
        Some(ch) => ch.map(|c| (c * y).max(0.0)),
        None if yc > EPS => cam.map(|c| (c * y / yc).max(0.0)),
        None => cam,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16x16 image as a sampler (nearest pixel, clamped).
    fn sampler(img: &[[f32; 3]]) -> impl Fn([f32; 2]) -> [f32; 3] + '_ {
        move |uv: [f32; 2]| {
            let x = ((uv[0] * 16.0) as i32).clamp(0, 15) as usize;
            let y = ((uv[1] * 16.0) as i32).clamp(0, 15) as usize;
            img[y * 16 + x]
        }
    }

    fn uv(x: usize, y: usize) -> [f32; 2] {
        [(x as f32 + 0.5) / 16.0, (y as f32 + 0.5) / 16.0]
    }

    const T: [f32; 2] = [1.0 / 16.0, 1.0 / 16.0];

    /// Left half dark, right half light.
    fn edge() -> Vec<[f32; 3]> {
        (0..256)
            .map(|i| if i % 16 < 8 { [0.2; 3] } else { [0.6; 3] })
            .collect()
    }

    fn noisy() -> Vec<[f32; 3]> {
        (0..256)
            .map(|i| {
                let n = ((i * 7919) % 13) as f32 / 13.0 - 0.5;
                [0.4 + 0.04 * n, 0.4 - 0.04 * n, 0.4 + 0.02 * n]
            })
            .collect()
    }

    fn params(s: Sharpening, n: NoiseReduction) -> DetailParams {
        DetailParams::resolve(&s, &n, false)
    }

    #[test]
    fn defaults_change_nothing() {
        let d = params(Sharpening::default(), NoiseReduction::default());
        assert!(!d.on());
    }

    #[test]
    fn sharpening_raises_edge_contrast_and_leaves_flat_areas() {
        let img = edge();
        let d = params(
            Sharpening {
                amount: 100.0,
                ..Default::default()
            },
            NoiseReduction::default(),
        );
        let s = sampler(&img);
        let dark = apply_detail(&s, uv(7, 8), T, img[8 * 16 + 7], [0.0; 2], &d);
        let light = apply_detail(&s, uv(8, 8), T, img[8 * 16 + 8], [0.0; 2], &d);
        assert!(dark[1] < 0.2 && light[1] > 0.6, "{dark:?} {light:?}");
        let flat = apply_detail(&s, uv(2, 8), T, img[8 * 16 + 2], [0.0; 2], &d);
        assert!((flat[1] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn detail_limits_halos() {
        let img = edge();
        let s = sampler(&img);
        let at = |detail: f32| {
            let d = params(
                Sharpening {
                    amount: 150.0,
                    detail,
                    ..Default::default()
                },
                NoiseReduction::default(),
            );
            apply_detail(&s, uv(8, 8), T, img[8 * 16 + 8], [0.0; 2], &d)[1]
        };
        assert!(at(0.0) < at(100.0));
    }

    #[test]
    fn masking_spares_smooth_areas() {
        let img: Vec<[f32; 3]> = noisy();
        let s = sampler(&img);
        let d = |masking: f32| {
            params(
                Sharpening {
                    amount: 100.0,
                    masking,
                    ..Default::default()
                },
                NoiseReduction::default(),
            )
        };
        let c = img[8 * 16 + 8];
        let unmasked = apply_detail(&s, uv(8, 8), T, c, [0.0; 2], &d(0.0));
        let masked = apply_detail(&s, uv(8, 8), T, c, [0.0; 2], &d(100.0));
        assert!((masked[1] - c[1]).abs() < (unmasked[1] - c[1]).abs());
    }

    #[test]
    fn luminance_noise_reduction_smooths_noise_but_keeps_edges() {
        let img = noisy();
        let s = sampler(&img);
        let d = params(
            Sharpening::default(),
            NoiseReduction {
                luminance: 80.0,
                ..Default::default()
            },
        );
        let spread = |f: &dyn Fn(usize) -> f32| {
            let v: Vec<f32> = (4..12).map(f).collect();
            v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
        };
        let before = spread(&|x| luma(img[8 * 16 + x]));
        let after = spread(&|x| luma(apply_detail(&s, uv(x, 8), T, img[8 * 16 + x], [0.0; 2], &d)));
        assert!(after < before * 0.7, "{before} -> {after}");
        // A real edge (much larger than the noise) stays.
        let e = edge();
        let s = sampler(&e);
        let dark = apply_detail(&s, uv(7, 8), T, e[8 * 16 + 7], [0.0; 2], &d);
        assert!((dark[1] - 0.2).abs() < 0.02, "{dark:?}");
    }

    #[test]
    fn color_noise_reduction_evens_out_chroma() {
        let img = noisy();
        let s = sampler(&img);
        let d = params(
            Sharpening::default(),
            NoiseReduction {
                color: 100.0,
                ..Default::default()
            },
        );
        let c = img[8 * 16 + 8];
        let out = apply_detail(&s, uv(8, 8), T, c, [0.0; 2], &d);
        let tint = |p: [f32; 3]| (p[0] - p[1]).abs();
        assert!(tint(out) < tint(c), "{c:?} -> {out:?}");
        // Brightness is kept.
        assert!((luma(out) - luma(c)).abs() < 1e-4);
    }

    #[test]
    fn two_scale_noise_reduction_is_only_for_version_6() {
        let n = NoiseReduction {
            luminance: 60.0,
            color: 50.0,
            color_smoothness: 100.0,
            ..Default::default()
        };
        let old = DetailParams::resolve(&Sharpening::default(), &n, false);
        assert_eq!((old.luminance_coarse, old.color_coarse), (0.0, 0.0));
        let new = DetailParams::resolve(&Sharpening::default(), &n, true);
        assert!((new.luminance_coarse - 0.3).abs() < 1e-6);
        assert!((new.color_coarse - 0.5).abs() < 1e-6);
        let off = DetailParams::resolve(&Sharpening::default(), &NoiseReduction::default(), true);
        assert_eq!(
            (off.luminance_coarse, off.color_coarse),
            (0.0, 0.0),
            "nothing without NR"
        );
    }

    #[test]
    fn coarse_color_evens_out_a_blotch_but_keeps_a_color_edge() {
        // A flat reddish blotch: the 5x5 filter sees only the blotch, so it stays red.
        let img = vec![[0.5, 0.4, 0.4]; 256];
        let s = sampler(&img);
        let n = NoiseReduction {
            color: 100.0,
            color_detail: 0.0,
            color_smoothness: 100.0,
            ..Default::default()
        };
        let c = img[8 * 16 + 8];
        let tint = |p: [f32; 3]| p[0] / p[1];
        let fine = apply_detail(&s, uv(8, 8), T, c, [1.0, 1.0], &params(Sharpening::default(), n));
        assert!((tint(fine) - 1.25).abs() < 1e-4, "single scale keeps the blotch");
        let two = DetailParams::resolve(&Sharpening::default(), &n, true);
        // The guide, blurred wider, says the area around it is neutral.
        let out = apply_detail(&s, uv(8, 8), T, c, [1.0, 1.0], &two);
        assert!(tint(out) < 1.1, "{out:?}");
        assert!((luma(out) - luma(c)).abs() < 1e-4, "brightness kept");
        // A strong color edge differs from the blurred chroma too much to be pulled.
        let tight = NoiseReduction {
            color_detail: 100.0,
            ..n
        };
        let two = DetailParams::resolve(&Sharpening::default(), &tight, true);
        let blue = [0.3, 0.3, 3.0];
        let out = apply_detail(&s, uv(8, 8), T, c, [blue[0], blue[2]], &two);
        assert!((tint(out) - 1.25).abs() < 0.01, "{out:?}");
    }

    #[test]
    fn coarse_luminance_smooths_wider_noise() {
        // Noise in 2x2 blocks, which a 5x5 filter only partly sees.
        let img: Vec<[f32; 3]> = (0..256)
            .map(|i| {
                let (x, y) = (i % 16 / 2, i / 16 / 2);
                let n = (((x * 7 + y * 13) * 7919) % 11) as f32 / 11.0 - 0.5;
                [0.4 + 0.05 * n; 3]
            })
            .collect();
        let s = sampler(&img);
        let n = NoiseReduction {
            luminance: 80.0,
            ..Default::default()
        };
        let spread = |d: &DetailParams| {
            let v: Vec<f32> = (4..12)
                .map(|x| luma(apply_detail(&s, uv(x, 8), T, img[8 * 16 + x], [0.0; 2], d)))
                .collect();
            v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
        };
        let one = spread(&DetailParams::resolve(&Sharpening::default(), &n, false));
        let two = spread(&DetailParams::resolve(&Sharpening::default(), &n, true));
        assert!(two < one, "{one} -> {two}");
    }
}
