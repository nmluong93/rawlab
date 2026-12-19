//! Local adjustments that need the neighbourhood of a pixel: Texture, Clarity, Dehaze, and
//! (from process version 5) Highlights and Shadows.
//!
//! Once per photo, three small "guide" images are built from the demosaiced camera RGB:
//!
//! - the **clarity guide** (512 to 1023 px on the long side): log2 luminance blurred at a large
//!   radius, and the dark channel (smallest of R, G, B, as-shot white balance) blurred the same
//!   way, which estimates haze;
//! - the **texture guide** (four times that size): log2 luminance blurred at a small radius;
//! - the **tone guide** (the clarity guide's size): log2 luminance smoothed by an edge-aware
//!   (bilateral) blur, which keeps strong edges sharp. It is the local brightness Highlights
//!   and Shadows move, so they do not leave halos along the horizon or a backlit subject.
//!
//! Per change, the develop step compares each pixel's log luminance with the guides: the
//! difference is local detail, which Clarity and Texture scale. Working in log2 makes the detail
//! independent of exposure, so the guides never need rebuilding when a slider moves.
//!
//! The GPU builds the same guides with the same arithmetic (`guide_extract.wgsl` and
//! `guide_blur.wgsl`) and samples them with the same manual bilinear filter, so both
//! pipelines agree.

use rayon::prelude::*;

use crate::develop::round_to_f16;

/// Luminance weights used for the guides, on camera RGB before white balance.
pub const GUIDE_LUMA: [f32; 3] = [0.25, 0.5, 0.25];
/// Floor for log2 luminance, so black pixels stay finite.
pub const LOG_FLOOR: f32 = 1e-6;
/// Target long side of the clarity guide; its block size is the power of two that gets closest
/// to this without going under.
const CLARITY_GUIDE_LONG: u32 = 512;
/// Clarity blur radius (Gaussian sigma) as a fraction of the guide's long side.
const CLARITY_SIGMA: f32 = 0.015;
/// Texture blur radius in texture-guide pixels.
const TEXTURE_SIGMA: f32 = 2.0;
/// Tone guide blur radius as a fraction of the guide's long side, and its cap (the GPU blur
/// takes at most 64 weights, so sigma may not pass 21).
const TONE_SIGMA: f32 = 0.02;
const TONE_SIGMA_MAX: f32 = 21.0;
/// Tone guide range sigma, in stops: neighbours this much brighter or darker count far less,
/// so the blur stops at edges.
pub const TONE_RANGE: f32 = 1.0;
/// Chroma guide blur radius in chroma-guide pixels. With the chroma guide's blocks (twice the
/// texture guide's), it reaches about 10 px of a 24 MP photo: the size of color blotches at
/// high ISO, which the 5x5 color noise reduction is too small to even out.
const CHROMA_SIGMA: f32 = 2.5;

/// A guide image: `channels` floats per pixel, row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub width: u32,
    pub height: u32,
    pub channels: usize,
    pub data: Vec<f32>,
}

/// Block sizes (powers of two) for the clarity and texture guides of a `w` x `h` image.
pub fn guide_blocks(w: u32, h: u32) -> (u32, u32) {
    let long = w.max(h).max(1);
    let mut m: u32 = 0;
    while (long >> (m + 1)) >= CLARITY_GUIDE_LONG {
        m += 1;
    }
    (1 << m, 1 << m.saturating_sub(2))
}

/// Size of a guide built with `block` from a `w` x `h` image (partial blocks at the edges count).
pub fn guide_size(w: u32, h: u32, block: u32) -> (u32, u32) {
    (w.div_ceil(block).max(1), h.div_ceil(block).max(1))
}

/// Gaussian sigma for the clarity guide of size `w` x `h`.
pub fn clarity_sigma(w: u32, h: u32) -> f32 {
    (w.max(h) as f32 * CLARITY_SIGMA).max(1.0)
}

/// Gaussian sigma for the tone guide of size `w` x `h`.
pub fn tone_sigma(w: u32, h: u32) -> f32 {
    (w.max(h) as f32 * TONE_SIGMA).clamp(1.0, TONE_SIGMA_MAX)
}

pub fn texture_sigma() -> f32 {
    TEXTURE_SIGMA
}

pub fn chroma_sigma() -> f32 {
    CHROMA_SIGMA
}

/// Block size of the chroma guide of a `w` x `h` image.
pub fn chroma_block(w: u32, h: u32) -> u32 {
    guide_blocks(w, h).1 * 2
}

/// Normalized Gaussian weights for offsets 0..=radius (radius = ceil(3 sigma)).
pub fn gaussian_weights(sigma: f32) -> Vec<f32> {
    let radius = (3.0 * sigma).ceil() as usize;
    let w: Vec<f32> = (0..=radius)
        .map(|i| (-(i as f32 * i as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total = w[0] + 2.0 * w[1..].iter().sum::<f32>();
    w.into_iter().map(|v| v / total).collect()
}

/// Average `block` x `block` tiles of camera RGB into log2 luminance and, when `with_dark`,
/// the dark channel (smallest white-balanced component of the tile average).
pub fn extract(cam: &[[f32; 3]], w: u32, h: u32, block: u32, wb: [f32; 3], with_dark: bool) -> Guide {
    let (gw, gh) = guide_size(w, h, block);
    let channels = if with_dark { 2 } else { 1 };
    let mut data = vec![0.0; (gw * gh) as usize * channels];
    data.par_chunks_mut(gw as usize * channels)
        .enumerate()
        .for_each(|(gy, row)| {
            for gx in 0..gw {
                let mut sum = [0.0f32; 3];
                let mut n = 0.0f32;
                for y in (gy as u32 * block)..((gy as u32 + 1) * block).min(h) {
                    for x in (gx * block)..((gx + 1) * block).min(w) {
                        let p = cam[(y * w + x) as usize];
                        for c in 0..3 {
                            sum[c] += p[c];
                        }
                        n += 1.0;
                    }
                }
                let avg = sum.map(|s| s / n);
                let lum = avg[0] * GUIDE_LUMA[0] + avg[1] * GUIDE_LUMA[1] + avg[2] * GUIDE_LUMA[2];
                let i = gx as usize * channels;
                row[i] = lum.max(LOG_FLOOR).log2();
                if with_dark {
                    row[i + 1] = (avg[0] * wb[0]).min(avg[1] * wb[1]).min(avg[2] * wb[2]).min(1.0);
                }
            }
        });
    Guide {
        width: gw,
        height: gh,
        channels,
        data,
    }
}

/// Average `block` x `block` tiles of camera RGB into chroma: red and blue over the guide
/// luminance ([`GUIDE_LUMA`]), which color noise reduction compares pixels with (green follows
/// from the two). Rounded to half-float precision like [`extract`].
pub fn extract_chroma(cam: &[[f32; 3]], w: u32, h: u32, block: u32) -> Guide {
    let (gw, gh) = guide_size(w, h, block);
    let mut data = vec![0.0; (gw * gh) as usize * 2];
    data.par_chunks_mut(gw as usize * 2)
        .enumerate()
        .for_each(|(gy, row)| {
            for gx in 0..gw {
                let mut sum = [0.0f32; 3];
                let mut n = 0.0f32;
                for y in (gy as u32 * block)..((gy as u32 + 1) * block).min(h) {
                    for x in (gx * block)..((gx + 1) * block).min(w) {
                        let p = cam[(y * w + x) as usize];
                        for c in 0..3 {
                            sum[c] += p[c];
                        }
                        n += 1.0;
                    }
                }
                let avg = sum.map(|s| s / n);
                let lum =
                    (avg[0] * GUIDE_LUMA[0] + avg[1] * GUIDE_LUMA[1] + avg[2] * GUIDE_LUMA[2]).max(LOG_FLOOR);
                row[gx as usize * 2] = round_to_f16(avg[0] / lum);
                row[gx as usize * 2 + 1] = round_to_f16(avg[2] / lum);
            }
        });
    Guide {
        width: gw,
        height: gh,
        channels: 2,
        data,
    }
}

/// Separable Gaussian blur with clamp-to-edge, horizontal then vertical. Values are rounded to
/// half-float precision between passes and at the end, like the GPU's 16-bit intermediate.
pub fn blur(g: &Guide, sigma: f32) -> Guide {
    let weights = gaussian_weights(sigma);
    let r = weights.len() as i64 - 1;
    let (w, h, ch) = (g.width as i64, g.height as i64, g.channels);
    let pass = |src: &[f32], horizontal: bool| {
        let mut out = vec![0.0; src.len()];
        out.par_chunks_mut(w as usize * ch)
            .enumerate()
            .for_each(|(y, row)| {
                for x in 0..w {
                    for c in 0..ch {
                        let mut acc = 0.0;
                        for k in -r..=r {
                            let (sx, sy) = if horizontal {
                                ((x + k).clamp(0, w - 1), y as i64)
                            } else {
                                (x, (y as i64 + k).clamp(0, h - 1))
                            };
                            acc +=
                                weights[k.unsigned_abs() as usize] * src[((sy * w + sx) as usize) * ch + c];
                        }
                        row[x as usize * ch + c] = round_to_f16(acc);
                    }
                }
            });
        out
    };
    let hpass = pass(&g.data, true);
    Guide {
        data: pass(&hpass, false),
        ..g.clone()
    }
}

/// Separable bilateral blur of a one-channel guide with clamp-to-edge, horizontal then
/// vertical: each neighbour's Gaussian weight is scaled by `exp(-d^2 / (2 range^2))`, where `d`
/// is its difference from the centre value. Rounded to half-float precision like [`blur`].
pub fn bilateral_blur(g: &Guide, sigma: f32, range: f32) -> Guide {
    assert_eq!(g.channels, 1, "the bilateral blur works on one channel");
    let weights = gaussian_weights(sigma);
    let r = weights.len() as i64 - 1;
    let inv = 1.0 / (2.0 * range * range);
    let (w, h) = (g.width as i64, g.height as i64);
    let pass = |src: &[f32], horizontal: bool| {
        let mut out = vec![0.0; src.len()];
        out.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
            for x in 0..w {
                let centre = src[(y as i64 * w + x) as usize];
                let (mut acc, mut total) = (0.0, 0.0);
                for k in -r..=r {
                    let (sx, sy) = if horizontal {
                        ((x + k).clamp(0, w - 1), y as i64)
                    } else {
                        (x, (y as i64 + k).clamp(0, h - 1))
                    };
                    let q = src[(sy * w + sx) as usize];
                    let d = q - centre;
                    let wt = weights[k.unsigned_abs() as usize] * (-d * d * inv).exp();
                    acc += wt * q;
                    total += wt;
                }
                row[x as usize] = round_to_f16(acc / total);
            }
        });
        out
    };
    let hpass = pass(&g.data, true);
    Guide {
        data: pass(&hpass, false),
        ..g.clone()
    }
}

/// The three guides of a photo (see the module docs).
#[derive(Debug, Clone, PartialEq)]
pub struct LocalGuides {
    pub clarity: Guide,
    pub texture: Guide,
    pub tone: Guide,
    /// Blurred chroma for two-scale color noise reduction (process version 6).
    pub chroma: Guide,
}

/// All guides for a demosaiced image, as the GPU builds them.
pub fn build_guides(cam: &[[f32; 3]], w: u32, h: u32, as_shot_wb: [f32; 3]) -> LocalGuides {
    let (cb, tb) = guide_blocks(w, h);
    let mut clarity = extract(cam, w, h, cb, as_shot_wb, true);
    clarity.data.iter_mut().for_each(|v| *v = round_to_f16(*v));
    let luminance = Guide {
        channels: 1,
        data: clarity.data.iter().step_by(2).copied().collect(),
        ..clarity.clone()
    };
    let tone = bilateral_blur(
        &luminance,
        tone_sigma(luminance.width, luminance.height),
        TONE_RANGE,
    );
    let clarity = blur(&clarity, clarity_sigma(clarity.width, clarity.height));
    let mut texture = extract(cam, w, h, tb, as_shot_wb, false);
    texture.data.iter_mut().for_each(|v| *v = round_to_f16(*v));
    let texture = blur(&texture, texture_sigma());
    let chroma = blur(&extract_chroma(cam, w, h, chroma_block(w, h)), chroma_sigma());
    LocalGuides {
        clarity,
        texture,
        tone,
        chroma,
    }
}

/// Bilinear sample at source uv (0..1), texel centres at (i + 0.5) / size, clamped at the edges.
/// The GPU does the same arithmetic by hand instead of using a sampler, so results match.
pub fn sample(g: &Guide, u: f32, v: f32, c: usize) -> f32 {
    let (w, h) = (g.width as f32, g.height as f32);
    let px = u * w - 0.5;
    let py = v * h - 0.5;
    let (x0, y0) = (px.floor(), py.floor());
    let (fx, fy) = (px - x0, py - y0);
    let at = |x: f32, y: f32| {
        let xi = x.clamp(0.0, w - 1.0) as usize;
        let yi = y.clamp(0.0, h - 1.0) as usize;
        g.data[(yi * g.width as usize + xi) * g.channels + c]
    };
    let top = at(x0, y0) + (at(x0 + 1.0, y0) - at(x0, y0)) * fx;
    let bottom = at(x0, y0 + 1.0) + (at(x0 + 1.0, y0 + 1.0) - at(x0, y0 + 1.0)) * fx;
    top + (bottom - top) * fy
}

/// What the develop step needs from the guides at one pixel.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LocalSample {
    /// Blurred log2 luminance, large radius.
    pub clarity_base: f32,
    /// Blurred dark channel (haze estimate), 0..1.
    pub haze: f32,
    /// Blurred log2 luminance, small radius.
    pub texture_base: f32,
    /// Edge-aware smoothed log2 luminance: the local brightness for Highlights and Shadows.
    pub tone_base: f32,
    /// Blurred chroma (red and blue over the guide luminance) for color noise reduction.
    pub chroma: [f32; 2],
}

pub fn sample_guides(g: &LocalGuides, u: f32, v: f32) -> LocalSample {
    LocalSample {
        clarity_base: sample(&g.clarity, u, v, 0),
        haze: sample(&g.clarity, u, v, 1),
        texture_base: sample(&g.texture, u, v, 0),
        tone_base: sample(&g.tone, u, v, 0),
        chroma: [sample(&g.chroma, u, v, 0), sample(&g.chroma, u, v, 1)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_sizes_follow_the_image() {
        assert_eq!(guide_blocks(64, 48), (1, 1));
        assert_eq!(guide_blocks(1023, 1000), (1, 1));
        assert_eq!(guide_blocks(1024, 1000), (2, 1));
        assert_eq!(guide_blocks(6000, 4000), (8, 2));
        assert_eq!(guide_blocks(9504, 6336), (16, 4));
        assert_eq!(guide_size(6000, 4000, 4), (1500, 1000));
        assert_eq!(guide_size(7, 5, 4), (2, 2));
    }

    #[test]
    fn gaussian_weights_sum_to_one() {
        for s in [1.0, 2.0, 11.3] {
            let w = gaussian_weights(s);
            let total = w[0] + 2.0 * w[1..].iter().sum::<f32>();
            assert!((total - 1.0).abs() < 1e-5);
            assert!(w.windows(2).all(|p| p[1] <= p[0]));
        }
    }

    #[test]
    fn extract_averages_blocks_and_keeps_partial_edges() {
        // 3x2 image, block 2: guide is 2x1; the right block holds one column.
        let cam = vec![
            [0.2, 0.2, 0.2],
            [0.4, 0.4, 0.4],
            [0.8, 0.1, 0.5],
            [0.2, 0.2, 0.2],
            [0.4, 0.4, 0.4],
            [0.8, 0.1, 0.5],
        ];
        let g = extract(&cam, 3, 2, 2, [1.0; 3], true);
        assert_eq!((g.width, g.height, g.channels), (2, 1, 2));
        assert!((g.data[0] - 0.3f32.log2()).abs() < 1e-5);
        let lum: f32 = 0.8 * 0.25 + 0.1 * 0.5 + 0.5 * 0.25;
        assert!((g.data[2] - lum.log2()).abs() < 1e-5);
        assert!(
            (g.data[3] - 0.1).abs() < 1e-6,
            "dark channel is the smallest component"
        );
    }

    #[test]
    fn blur_keeps_flat_images_flat_and_spreads_a_spike() {
        let flat = Guide {
            width: 9,
            height: 7,
            channels: 1,
            data: vec![-2.0; 63],
        };
        assert!(blur(&flat, 2.0).data.iter().all(|v| (v + 2.0).abs() < 1e-3));
        let mut spike = flat.clone();
        spike.data.iter_mut().for_each(|v| *v = 0.0);
        spike.data[3 * 9 + 4] = 1.0;
        let b = blur(&spike, 1.0);
        assert!(b.data[3 * 9 + 4] < 0.5 && b.data[3 * 9 + 5] > 0.0);
        let total: f32 = b.data.iter().sum();
        assert!((total - 1.0).abs() < 1e-2, "{total}");
    }

    #[test]
    fn bilateral_blur_smooths_texture_but_keeps_a_strong_edge() {
        // Left half dark (-6 stops), right half bright (-1), with +-0.1 stop ripple.
        let (w, h) = (40u32, 8u32);
        let data = (0..w * h)
            .map(|i| {
                let x = i % w;
                let ripple = if (x + i / w).is_multiple_of(2) { 0.1 } else { -0.1 };
                (if x < w / 2 { -6.0 } else { -1.0 }) + ripple
            })
            .collect();
        let g = Guide {
            width: w,
            height: h,
            channels: 1,
            data,
        };
        let b = bilateral_blur(&g, 4.0, TONE_RANGE);
        let at = |x: u32| b.data[(4 * w + x) as usize];
        // The ripple is gone...
        assert!(
            (at(5) + 6.0).abs() < 0.03 && (at(30) + 1.0).abs() < 0.03,
            "{} {}",
            at(5),
            at(30)
        );
        // ...and the pixels right next to the edge stay on their own side; a Gaussian of the
        // same radius would pull them about 1.5 stops toward each other.
        assert!((at(w / 2 - 1) + 6.0).abs() < 0.05, "{}", at(w / 2 - 1));
        assert!((at(w / 2) + 1.0).abs() < 0.05, "{}", at(w / 2));
        let gauss = blur(&g, 4.0);
        assert!((gauss.data[(4 * w + w / 2 - 1) as usize] + 6.0).abs() > 1.0);
    }

    #[test]
    fn the_tone_guide_has_the_clarity_guides_size() {
        let cam = vec![[0.2, 0.3, 0.1]; 64 * 48];
        let g = build_guides(&cam, 64, 48, [1.0; 3]);
        assert_eq!(
            (g.tone.width, g.tone.height, g.tone.channels),
            (g.clarity.width, g.clarity.height, 1)
        );
        let lum: f32 = 0.2 * 0.25 + 0.3 * 0.5 + 0.1 * 0.25;
        assert!(g.tone.data.iter().all(|v| (v - lum.log2()).abs() < 1e-2));
    }

    #[test]
    fn bilinear_sample_hits_texel_centres_and_interpolates() {
        let g = Guide {
            width: 2,
            height: 1,
            channels: 1,
            data: vec![0.0, 1.0],
        };
        assert_eq!(sample(&g, 0.25, 0.5, 0), 0.0);
        assert_eq!(sample(&g, 0.75, 0.5, 0), 1.0);
        assert!((sample(&g, 0.5, 0.5, 0) - 0.5).abs() < 1e-6);
        assert_eq!(sample(&g, 0.0, 0.5, 0), 0.0, "clamped at the edge");
        assert_eq!(sample(&g, 1.0, 0.5, 0), 1.0);
    }
}
