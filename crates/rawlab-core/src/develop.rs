//! Develop math (process version 1) and the CPU reference pipeline.
//!
//! The GPU shaders in `rawlab-gpu` implement exactly the same steps. The CPU version is the
//! specification: it is used in tests and as a fallback, and GPU output must match it.

use rayon::prelude::*;

use crate::color::{self, Mat3};
use crate::decode::RawFrame;
use crate::recipe::{EditRecipe, WhiteBalance};

/// Recipe values resolved into the numbers the pipeline uses directly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DevelopParams {
    /// Multipliers applied to camera RGB, scaled so the smallest is 1.
    pub wb: [f32; 3],
    /// White-balanced camera RGB to linear Rec.2020.
    pub cam_to_rgb: Mat3,
    /// Linear Rec.2020 to linear sRGB (display and JPEG output).
    pub rgb_to_out: Mat3,
    /// 2^exposure
    pub exposure_gain: f32,
    /// Tone sliders scaled to -1..1.
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
}

impl DevelopParams {
    pub fn resolve(frame: &RawFrame, recipe: &EditRecipe) -> Self {
        let r = recipe.clamped();
        let mult = match r.white_balance {
            WhiteBalance::AsShot => frame.as_shot_wb,
            WhiteBalance::Custom { temperature, tint } => {
                color::multipliers_for_temp_tint(&frame.xyz_to_cam, temperature, tint)
            }
        };
        let min = mult.iter().cloned().fold(f32::INFINITY, f32::min).max(1e-6);
        Self {
            wb: mult.map(|m| m / min),
            cam_to_rgb: color::cam_to_rec2020(&frame.xyz_to_cam),
            rgb_to_out: color::rec2020_to_srgb(),
            exposure_gain: r.exposure.exp2(),
            contrast: r.contrast / 100.0,
            highlights: r.highlights / 100.0,
            shadows: r.shadows / 100.0,
            whites: r.whites / 100.0,
            blacks: r.blacks / 100.0,
        }
    }
}

/// As-shot white balance expressed as temperature and tint, for the UI.
pub fn as_shot_temp_tint(frame: &RawFrame) -> (f32, f32) {
    color::temp_tint_from_multipliers(&frame.xyz_to_cam, frame.as_shot_wb)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn bell(x: f32, center: f32, width: f32) -> f32 {
    let d = (x - center) / width;
    (-d * d).exp()
}

/// Gamma used to move luminance into a perceptual domain for tone work.
const TONE_GAMMA: f32 = 2.2;
/// Where the highlight shoulder starts (perceptual domain).
const SHOULDER: f32 = 0.85;

/// Process version 1 tone mapping on perceptual luminance `v` (0 = black, 1 = white).
pub fn tone_v1(v: f32, p: &DevelopParams) -> f32 {
    let mut v = v;
    v += p.shadows * 0.25 * bell(v, 0.25, 0.22);
    v += p.highlights * 0.25 * bell(v, 0.75, 0.22);
    v += p.blacks * 0.08 * (1.0 - smoothstep(0.0, 0.35, v));
    v += p.whites * 0.10 * smoothstep(0.55, 1.0, v);
    v = v.max(0.0);

    // Contrast acts on the 0..1 part; anything above 1 is carried along unchanged.
    let base = v.min(1.0);
    let over = v - base;
    let shaped = if p.contrast >= 0.0 {
        let s = base * base * (3.0 - 2.0 * base);
        base + (s - base) * p.contrast
    } else {
        0.5 + (base - 0.5) * (1.0 + 0.5 * p.contrast)
    };
    v = shaped + over;

    // Soft shoulder rolls highlights into white instead of clipping hard.
    if v > SHOULDER {
        let room = 1.0 - SHOULDER;
        v = SHOULDER + room * (1.0 - (-(v - SHOULDER) / room).exp());
    }
    v
}

/// Develop one demosaiced camera-RGB pixel (normalized 0..1, before white balance) into
/// linear sRGB 0..1.
pub fn develop_pixel(cam: [f32; 3], p: &DevelopParams) -> [f32; 3] {
    // White balance, then clip so saturated highlights stay neutral instead of turning pink.
    let wb = [
        (cam[0] * p.wb[0]).min(1.0),
        (cam[1] * p.wb[1]).min(1.0),
        (cam[2] * p.wb[2]).min(1.0),
    ];
    let rgb = color::mul_vec(&p.cam_to_rgb, wb).map(|c| c.max(0.0) * p.exposure_gain);

    let l =
        rgb[0] * color::REC2020_LUMA[0] + rgb[1] * color::REC2020_LUMA[1] + rgb[2] * color::REC2020_LUMA[2];
    let v = l.max(0.0).powf(1.0 / TONE_GAMMA);
    let l2 = tone_v1(v, p).powf(TONE_GAMMA);
    let toned = if l > 1e-6 {
        rgb.map(|c| c * (l2 / l))
    } else {
        [l2; 3]
    };

    color::mul_vec(&p.rgb_to_out, toned).map(|c| c.clamp(0.0, 1.0))
}

/// Bilinear demosaic of the whole frame into normalized camera RGB (before white balance).
///
/// For each output pixel and channel, averages the same-color photosites in its 3x3
/// neighbourhood. For a standard Bayer tile this is exactly bilinear interpolation.
pub fn demosaic_bilinear(frame: &RawFrame) -> Vec<[f32; 3]> {
    let (w, h) = (frame.width as i64, frame.height as i64);
    let mut out = vec![[0.0f32; 3]; (w * h) as usize];
    out.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        let y = y as i64;
        for (x, px) in row.iter_mut().enumerate() {
            let x = x as i64;
            let mut sum = [0.0f32; 3];
            let mut cnt = [0u32; 3];
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let sx = (x + dx).clamp(0, w - 1) as u32;
                    let sy = (y + dy).clamp(0, h - 1) as u32;
                    let c = frame.color_at(sx, sy) as usize;
                    let raw = frame.data[(sy as i64 * w + sx as i64) as usize] as f32;
                    let black = frame.black_at(sx, sy);
                    sum[c] += ((raw - black) / (frame.white - black)).max(0.0);
                    cnt[c] += 1;
                }
            }
            for c in 0..3 {
                px[c] = if cnt[c] > 0 { sum[c] / cnt[c] as f32 } else { 0.0 };
            }
        }
    });
    out
}

/// An 8-bit sRGB image, 3 bytes per pixel.
#[derive(Debug, Clone)]
pub struct Rgb8Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Full CPU reference render: demosaic, develop, orient, encode to 8-bit sRGB.
pub fn render_cpu(frame: &RawFrame, recipe: &EditRecipe) -> Rgb8Image {
    let p = DevelopParams::resolve(frame, recipe);
    let cam = demosaic_bilinear(frame);
    let (sw, sh) = (frame.width, frame.height);
    let (dw, dh) = frame.display_size();
    let m = frame.orientation.display_to_source();
    let mut pixels = vec![0u8; (dw * dh * 3) as usize];
    pixels
        .par_chunks_mut((dw * 3) as usize)
        .enumerate()
        .for_each(|(dy, row)| {
            for dx in 0..dw {
                // Map pixel centres through the orientation transform.
                let u = (dx as f32 + 0.5) / dw as f32;
                let v = (dy as f32 + 0.5) / dh as f32;
                let su = m[0][0] * u + m[0][1] * v + m[0][2];
                let sv = m[1][0] * u + m[1][1] * v + m[1][2];
                let sx = ((su * sw as f32) as u32).min(sw - 1);
                let sy = ((sv * sh as f32) as u32).min(sh - 1);
                let out = develop_pixel(cam[(sy * sw + sx) as usize], &p);
                let i = (dx * 3) as usize;
                for c in 0..3 {
                    row[i + c] = (color::srgb_encode(out[c]) * 255.0 + 0.5) as u8;
                }
            }
        });
    Rgb8Image {
        width: dw,
        height: dh,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Orientation;
    use crate::synthetic::flat_frame;

    #[test]
    fn demosaic_recovers_flat_color() {
        let f = flat_frame(8, 6, [0.2, 0.5, 0.8]);
        for px in demosaic_bilinear(&f) {
            assert!((px[0] - 0.2).abs() < 1e-3 && (px[1] - 0.5).abs() < 1e-3 && (px[2] - 0.8).abs() < 1e-3);
        }
    }

    #[test]
    fn neutral_tone_is_near_identity_below_shoulder() {
        let p = DevelopParams::resolve(&flat_frame(2, 2, [0.0; 3]), &EditRecipe::default());
        for v in [0.0, 0.1, 0.3, 0.5, 0.7, 0.84] {
            assert!((tone_v1(v, &p) - v).abs() < 1e-3, "{v}");
        }
        assert!(tone_v1(2.0, &p) < 1.0);
    }

    #[test]
    fn sliders_move_in_the_right_direction() {
        let f = flat_frame(2, 2, [0.0; 3]);
        let base = DevelopParams::resolve(&f, &EditRecipe::default());
        let with = |r: EditRecipe| DevelopParams::resolve(&f, &r);
        let p = with(EditRecipe {
            shadows: 100.0,
            ..Default::default()
        });
        assert!(tone_v1(0.25, &p) > tone_v1(0.25, &base));
        let p = with(EditRecipe {
            highlights: -100.0,
            ..Default::default()
        });
        assert!(tone_v1(0.75, &p) < tone_v1(0.75, &base));
        let p = with(EditRecipe {
            contrast: 100.0,
            ..Default::default()
        });
        assert!(tone_v1(0.2, &p) < 0.2 && tone_v1(0.8, &p) > tone_v1(0.8, &base) - 0.05);
        let p = with(EditRecipe {
            blacks: -100.0,
            ..Default::default()
        });
        assert!(tone_v1(0.1, &p) < 0.1);
    }

    #[test]
    fn exposure_plus_one_doubles_mid_grey() {
        let f = flat_frame(2, 2, [0.1, 0.1, 0.1]);
        let p0 = DevelopParams::resolve(&f, &EditRecipe::default());
        let p1 = DevelopParams::resolve(
            &f,
            &EditRecipe {
                exposure: 1.0,
                ..Default::default()
            },
        );
        let a = develop_pixel([0.1; 3], &p0);
        let b = develop_pixel([0.1; 3], &p1);
        assert!((b[1] / a[1] - 2.0).abs() < 0.02, "{a:?} {b:?}");
    }

    #[test]
    fn grey_stays_grey() {
        let f = flat_frame(2, 2, [0.0; 3]);
        let p = DevelopParams::resolve(
            &f,
            &EditRecipe {
                contrast: 40.0,
                shadows: 30.0,
                ..Default::default()
            },
        );
        let out = develop_pixel([0.3, 0.3, 0.3], &p);
        assert!(
            (out[0] - out[1]).abs() < 1e-3 && (out[1] - out[2]).abs() < 1e-3,
            "{out:?}"
        );
    }

    #[test]
    fn render_respects_rotation() {
        let mut f = flat_frame(6, 4, [0.3, 0.3, 0.3]);
        f.orientation = Orientation::Rotate90;
        let img = render_cpu(&f, &EditRecipe::default());
        assert_eq!((img.width, img.height), (4, 6));
        assert_eq!(img.pixels.len(), 4 * 6 * 3);
    }
}
