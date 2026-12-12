//! Develop math (process version 1) and the CPU reference pipeline.
//!
//! The GPU shaders in `rawlab-gpu` implement exactly the same steps. The CPU version is the
//! specification: it is used in tests and as a fallback, and GPU output must match it.

use rayon::prelude::*;

use crate::color::{self, Mat3};
use crate::curve::{self, CurveLut};
use crate::decode::RawFrame;
use crate::local::{self, LocalSample};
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
    /// Tone curve table, used when `curve_on`.
    pub curve: CurveLut,
    pub curve_on: bool,
    /// Color mixer per band: hue shift (radians), saturation change and luminance change
    /// (each -1..1 scaled), and unused. Order of [`HSL_CENTERS_DEG`].
    pub hsl: [[f32; 4]; 8],
    /// Vibrance and saturation, -1..1.
    pub vibrance: f32,
    pub saturation: f32,
    /// Texture and Clarity: how strongly local detail (in stops) is scaled; Dehaze -1..1.
    pub texture: f32,
    pub clarity: f32,
    pub dehaze: f32,
    /// True when Texture, Clarity or Dehaze is set, so the guides are read.
    pub local_on: bool,
    /// True when any color mixer, vibrance or saturation value is set. When false the Oklab
    /// stage is skipped, so photos without these edits render exactly as before.
    pub color_on: bool,
}

/// Hue (degrees, Oklab LCh) at the centre of each color mixer range: red, orange, yellow, green,
/// aqua, blue, purple, magenta. These are the hues of the matching pure sRGB colors.
pub const HSL_CENTERS_DEG: [f32; 8] = [29.0, 56.0, 110.0, 142.0, 195.0, 264.0, 295.0, 328.0];

/// Local detail gain of Clarity and Texture at 100 (detail is multiplied by 1 + this).
const CLARITY_STRENGTH: f32 = 0.7;
const TEXTURE_STRENGTH: f32 = 0.6;
/// Largest local brightness change from Clarity and Texture together, in stops.
const LOCAL_LIMIT_STOPS: f32 = 2.0;
/// How much haze Dehaze at 100 removes (fraction of the estimated haze), and the least
/// transmission it leaves, so dense haze is not pushed to black.
const DEHAZE_STRENGTH: f32 = 0.9;
const DEHAZE_MIN_T: f32 = 0.2;
/// Negative Dehaze blends toward this grey, by up to this much.
const ADD_HAZE_GREY: f32 = 0.8;
const ADD_HAZE_STRENGTH: f32 = 0.5;

/// How far a hue slider at 100 moves a color toward its neighbour range, as a fraction of the gap.
const HSL_HUE_REACH: f32 = 0.75;
/// Luminance change of a color mixer luminance slider at 100 (fraction of Oklab L).
const HSL_LUM_STRENGTH: f32 = 0.5;
/// Chroma (Oklab) at which a color counts as fully colored for the luminance sliders.
const HSL_LUM_CHROMA: f32 = 0.1;
/// Chroma above which vibrance stops boosting (Oklab).
const VIBRANCE_CHROMA: f32 = 0.25;
/// Skin hue (degrees) that positive vibrance protects, and how wide the protection is.
const SKIN_HUE_DEG: f32 = 60.0;
const SKIN_WIDTH_DEG: f32 = 25.0;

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
        let curve_on = !curve::is_identity(&r.tone_curve);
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
            // Most edits leave the curve alone; skip baking it on every slider change then.
            curve: if curve_on {
                curve::bake(&r.tone_curve)
            } else {
                curve::IDENTITY_LUT
            },
            curve_on,
            hsl: hsl_params(&r),
            texture: r.texture / 100.0 * TEXTURE_STRENGTH,
            clarity: r.clarity / 100.0 * CLARITY_STRENGTH,
            dehaze: r.dehaze / 100.0,
            local_on: r.texture != 0.0 || r.clarity != 0.0 || r.dehaze != 0.0,
            vibrance: r.vibrance / 100.0,
            saturation: r.saturation / 100.0,
            color_on: r.vibrance != 0.0
                || r.saturation != 0.0
                || r.hsl.iter().any(|b| *b != crate::recipe::HslBand::default()),
        }
    }
}

fn hsl_params(r: &EditRecipe) -> [[f32; 4]; 8] {
    let c = HSL_CENTERS_DEG;
    std::array::from_fn(|i| {
        let b = r.hsl[i];
        let next = if i == 7 { c[0] + 360.0 } else { c[i + 1] };
        let prev = if i == 0 { c[7] - 360.0 } else { c[i - 1] };
        let gap = if b.hue >= 0.0 { next - c[i] } else { c[i] - prev };
        [
            (b.hue / 100.0 * gap * HSL_HUE_REACH).to_radians(),
            b.saturation / 100.0,
            b.luminance / 100.0,
            0.0,
        ]
    })
}

/// The two color mixer ranges a hue (degrees, 0..360) falls between, and their weights.
pub fn hsl_weights(hue_deg: f32) -> (usize, usize, f32, f32) {
    let c = HSL_CENTERS_DEG;
    let h = if hue_deg < c[0] { hue_deg + 360.0 } else { hue_deg };
    for k in 0..8 {
        let next = if k == 7 { c[0] + 360.0 } else { c[k + 1] };
        if h < next || k == 7 {
            let t = smoothstep(c[k], next, h);
            return (k, (k + 1) % 8, 1.0 - t, t);
        }
    }
    unreachable!()
}

/// Color mixer, vibrance and saturation on one linear sRGB pixel, in Oklab LCh.
pub fn adjust_color(rgb: [f32; 3], p: &DevelopParams) -> [f32; 3] {
    let [l, a, b] = color::srgb_to_oklab(rgb);
    let chroma0 = (a * a + b * b).sqrt();
    let mut chroma = chroma0;
    let hue = b.atan2(a);
    let deg = if hue < 0.0 {
        hue.to_degrees() + 360.0
    } else {
        hue.to_degrees()
    };
    let (i, j, wi, wj) = hsl_weights(deg);
    let (bi, bj) = (p.hsl[i], p.hsl[j]);
    let shift = wi * bi[0] + wj * bj[0];
    let sat = wi * bi[1] + wj * bj[1];
    let lum = wi * bi[2] + wj * bj[2];

    let lum_gate = smoothstep(0.0, HSL_LUM_CHROMA, chroma);
    let l = l * (1.0 + HSL_LUM_STRENGTH * lum * lum_gate);
    chroma *= (1.0 + sat).max(0.0);

    let skin = if p.vibrance > 0.0 {
        let d = ((deg - SKIN_HUE_DEG + 540.0) % 360.0) - 180.0;
        1.0 - 0.5 * bell(d, 0.0, SKIN_WIDTH_DEG)
    } else {
        1.0
    };
    chroma *= 1.0 + p.vibrance * skin * (1.0 - smoothstep(0.0, VIBRANCE_CHROMA, chroma));
    chroma *= 1.0 + p.saturation;

    // Scale and rotate (a, b) instead of rebuilding it from the hue angle: GPU sin and cos are
    // only guaranteed to about 5e-4, which strong saturation edits would make visible. The hue
    // angle above only picks weights, where that error does not matter.
    let k = if chroma0 > 1e-8 { chroma / chroma0 } else { 0.0 };
    let (sin, cos) = sin_cos_small(shift);
    let (a, b) = (a * k, b * k);
    color::oklab_to_srgb([l, a * cos - b * sin, a * sin + b * cos])
}

/// Sine and cosine by Taylor series, accurate to about 1e-7 for |x| <= 1.2 (the largest hue
/// shift is about 0.9). The GPU shader uses the same series, so both give the same result.
pub fn sin_cos_small(x: f32) -> (f32, f32) {
    let x2 = x * x;
    let sin =
        x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0 * (1.0 - x2 / 110.0)))));
    let cos = 1.0 - x2 / 2.0 * (1.0 - x2 / 12.0 * (1.0 - x2 / 30.0 * (1.0 - x2 / 56.0 * (1.0 - x2 / 90.0))));
    (sin, cos)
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
    develop_pixel_local(cam, LocalSample::default(), p)
}

/// Texture, Clarity and Dehaze on linear Rec.2020 `rgb` (after exposure). `cam` is the same
/// pixel before white balance, which the guides were built from.
pub fn apply_local(rgb: [f32; 3], cam: [f32; 3], ls: LocalSample, p: &DevelopParams) -> [f32; 3] {
    let g = local::GUIDE_LUMA;
    let lp = (cam[0] * g[0] + cam[1] * g[1] + cam[2] * g[2])
        .max(local::LOG_FLOOR)
        .log2();
    let y =
        rgb[0] * color::REC2020_LUMA[0] + rgb[1] * color::REC2020_LUMA[1] + rgb[2] * color::REC2020_LUMA[2];
    let v = y.max(0.0).powf(1.0 / TONE_GAMMA).min(1.0);
    // Clarity works mostly on midtones; Texture reaches further into shadows and highlights.
    let mid = 4.0 * v * (1.0 - v);
    let stops = (p.clarity * (lp - ls.clarity_base) * mid
        + p.texture * (lp - ls.texture_base) * (0.5 + 0.5 * mid))
        .clamp(-LOCAL_LIMIT_STOPS, LOCAL_LIMIT_STOPS);
    let mut rgb = rgb.map(|c| c * stops.exp2());

    // Dehaze inverts the haze model I = J t + A (1 - t) with airlight A = 1 and the haze
    // amount taken from the blurred dark channel. Negative values add haze instead.
    let haze = (ls.haze * p.exposure_gain).clamp(0.0, 1.0);
    if p.dehaze > 0.0 {
        let t = (1.0 - DEHAZE_STRENGTH * p.dehaze * haze).max(DEHAZE_MIN_T);
        rgb = rgb.map(|c| ((c - (1.0 - t)) / t).max(0.0));
    } else if p.dehaze < 0.0 {
        let k = -p.dehaze * ADD_HAZE_STRENGTH;
        rgb = rgb.map(|c| c + (ADD_HAZE_GREY - c) * k);
    }
    rgb
}

/// [`develop_pixel`] with the guide values for this pixel, used when Texture, Clarity or
/// Dehaze is set.
pub fn develop_pixel_local(cam: [f32; 3], ls: LocalSample, p: &DevelopParams) -> [f32; 3] {
    // White balance, then clip so saturated highlights stay neutral instead of turning pink.
    let wb = [
        (cam[0] * p.wb[0]).min(1.0),
        (cam[1] * p.wb[1]).min(1.0),
        (cam[2] * p.wb[2]).min(1.0),
    ];
    let mut rgb = color::mul_vec(&p.cam_to_rgb, wb).map(|c| c.max(0.0) * p.exposure_gain);
    if p.local_on {
        rgb = apply_local(rgb, cam, ls, p);
    }

    let l =
        rgb[0] * color::REC2020_LUMA[0] + rgb[1] * color::REC2020_LUMA[1] + rgb[2] * color::REC2020_LUMA[2];
    let v = l.max(0.0).powf(1.0 / TONE_GAMMA);
    let l2 = tone_v1(v, p).powf(TONE_GAMMA);
    let mut toned = if l > 1e-6 {
        rgb.map(|c| c * (l2 / l))
    } else {
        [l2; 3]
    };

    if p.curve_on {
        for (c, v) in toned.iter_mut().enumerate() {
            // Channels are never negative here, but clamp anyway: pow of a negative base is NaN
            // on the CPU and undefined on the GPU.
            let g = curve::apply(&p.curve, c, v.max(0.0).powf(1.0 / curve::CURVE_GAMMA));
            *v = g.max(0.0).powf(curve::CURVE_GAMMA);
        }
    }

    let mut out = color::mul_vec(&p.rgb_to_out, toned);
    if p.color_on {
        out = adjust_color(out, p);
    }
    out.map(|c| c.clamp(0.0, 1.0))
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
                px[c] = round_to_f16(if cnt[c] > 0 { sum[c] / cnt[c] as f32 } else { 0.0 });
            }
        }
    });
    out
}

/// Round to the nearest half-float value (10-bit mantissa, round half to even). The GPU keeps
/// the demosaiced image in a half-float texture; doing the same here keeps the reference in step,
/// because strong color edits amplify the rounding difference past the test tolerance.
/// Values are 0..~1, so the half-float subnormal and overflow ranges do not come up.
pub fn round_to_f16(x: f32) -> f32 {
    let bits = x.to_bits();
    let lsb = (bits >> 13) & 1;
    let rounded = bits.wrapping_add(0x0FFF + lsb) & !0x1FFF;
    f32::from_bits(rounded)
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
    let guides = p
        .local_on
        .then(|| local::build_guides(&cam, frame.width, frame.height, frame.as_shot_wb));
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
                let ls = guides
                    .as_ref()
                    .map(|(c, t)| local::sample_guides(c, t, su, sv))
                    .unwrap_or_default();
                let out = develop_pixel_local(cam[(sy * sw + sx) as usize], ls, &p);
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
    use crate::recipe::HslBand;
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

    fn params(r: EditRecipe) -> DevelopParams {
        DevelopParams::resolve(&flat_frame(2, 2, [0.0; 3]), &r)
    }

    /// Oklab chroma and hue (degrees) of a linear sRGB color.
    fn lch(rgb: [f32; 3]) -> (f32, f32, f32) {
        let [l, a, b] = color::srgb_to_oklab(rgb);
        let h = b.atan2(a).to_degrees();
        (l, (a * a + b * b).sqrt(), if h < 0.0 { h + 360.0 } else { h })
    }

    #[test]
    fn small_angle_sin_cos_is_accurate() {
        for i in -120..=120 {
            let x = i as f32 / 100.0;
            let (s, c) = sin_cos_small(x);
            assert!((s - x.sin()).abs() < 1e-6 && (c - x.cos()).abs() < 1e-6, "{x}");
        }
    }

    #[test]
    fn rounds_like_half_float() {
        // Half floats have 11 significant bits: 1 + 2^-10 is representable, 1 + 2^-12 is not.
        assert_eq!(round_to_f16(1.0 + 1.0 / 1024.0), 1.0 + 1.0 / 1024.0);
        assert_eq!(round_to_f16(1.0 + 1.0 / 4096.0), 1.0);
        assert_eq!(round_to_f16(1.0 + 3.0 / 2048.0), 1.0 + 2.0 / 1024.0); // tie rounds to even
        assert_eq!(round_to_f16(0.0), 0.0);
        assert!((round_to_f16(0.123_456) - 0.123_456).abs() < 0.123_456 / 2048.0);
    }

    #[test]
    fn new_controls_at_default_change_nothing() {
        let p = params(EditRecipe::default());
        assert!(!p.curve_on && !p.color_on);
        // With the stages forced on, neutral settings still give the same pixel.
        let mut forced = p;
        forced.curve_on = true;
        forced.color_on = true;
        for cam in [[0.1, 0.2, 0.3], [0.5, 0.5, 0.5], [0.9, 0.4, 0.05]] {
            let a = develop_pixel(cam, &p);
            let b = develop_pixel(cam, &forced);
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 1e-4, "{cam:?}: {a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn hsl_weights_cover_the_wheel() {
        for d in 0..360 {
            let (i, j, wi, wj) = hsl_weights(d as f32);
            assert!((wi + wj - 1.0).abs() < 1e-5 && j == (i + 1) % 8, "{d}");
        }
        assert_eq!(hsl_weights(29.0).0, 0);
        assert_eq!(hsl_weights(264.0), (5, 6, 1.0, 0.0));
        // Hues just below red's centre wrap to the magenta-red segment.
        let (i, j, _, wj) = hsl_weights(10.0);
        assert_eq!((i, j), (7, 0));
        assert!(wj > 0.5);
    }

    #[test]
    fn saturation_and_vibrance_change_chroma() {
        let px = [0.6, 0.3, 0.2];
        let (_, c0, _) = lch(px);
        let more = adjust_color(
            px,
            &params(EditRecipe {
                saturation: 50.0,
                ..Default::default()
            }),
        );
        assert!((lch(more).1 / c0 - 1.5).abs() < 0.01);
        let grey = adjust_color(
            px,
            &params(EditRecipe {
                saturation: -100.0,
                ..Default::default()
            }),
        );
        assert!(lch(grey).1 < 1e-3);

        // Vibrance boosts muted colors more than vivid ones.
        let muted = [0.35, 0.3, 0.4];
        let vivid = [0.9, 0.05, 0.6];
        let v = params(EditRecipe {
            vibrance: 100.0,
            ..Default::default()
        });
        let gain = |px: [f32; 3]| lch(adjust_color(px, &v)).1 / lch(px).1;
        assert!(gain(muted) > gain(vivid) + 0.2, "{} {}", gain(muted), gain(vivid));
        let less = params(EditRecipe {
            vibrance: -100.0,
            ..Default::default()
        });
        assert!(lch(adjust_color(muted, &less)).1 < lch(muted).1 * 0.5);
    }

    #[test]
    fn vibrance_protects_skin_tones() {
        let v = params(EditRecipe {
            vibrance: 100.0,
            ..Default::default()
        });
        // Two colors with similar chroma: a skin tone (hue near 60) and a muted blue.
        let skin = [0.45, 0.3, 0.22];
        let blue = [0.22, 0.28, 0.45];
        let gain = |px: [f32; 3]| lch(adjust_color(px, &v)).1 / lch(px).1;
        assert!(gain(skin) < gain(blue), "{} {}", gain(skin), gain(blue));
    }

    #[test]
    fn color_mixer_moves_only_its_range() {
        let mut r = EditRecipe::default();
        r.hsl[5] = HslBand {
            hue: 0.0,
            saturation: -100.0,
            luminance: -100.0,
        };
        let p = params(r);
        let blue = [0.05, 0.1, 0.8];
        let red = [0.8, 0.05, 0.05];
        let (bl, bc, _) = lch(blue);
        let (l2, c2, _) = lch(adjust_color(blue, &p));
        assert!(c2 < bc * 0.2 && l2 < bl * 0.7, "{bc} -> {c2}, {bl} -> {l2}");
        let red_out = adjust_color(red, &p);
        for c in 0..3 {
            assert!((red_out[c] - red[c]).abs() < 1e-4, "{red_out:?}");
        }
        // Greys have no hue, so the luminance slider leaves them alone.
        let g = adjust_color([0.3; 3], &p);
        assert!((g[0] - 0.3).abs() < 1e-4 && (g[2] - 0.3).abs() < 1e-4, "{g:?}");
    }

    #[test]
    fn hue_slider_moves_toward_the_neighbour() {
        let red = [0.8, 0.05, 0.05];
        let (_, _, h0) = lch(red);
        let mut r = EditRecipe::default();
        r.hsl[0].hue = 100.0;
        let (_, _, up) = lch(adjust_color(red, &params(r.clone())));
        r.hsl[0].hue = -100.0;
        let (_, _, down) = lch(adjust_color(red, &params(r)));
        assert!(up > h0 + 10.0, "toward orange: {h0} -> {up}");
        let down = if down > 180.0 { down - 360.0 } else { down };
        assert!(down < h0 - 10.0, "toward magenta: {h0} -> {down}");
    }

    #[test]
    fn tone_curve_applies_in_develop() {
        let mut r = EditRecipe::default();
        r.tone_curve.point = vec![
            crate::CurvePoint { x: 0.0, y: 0.0 },
            crate::CurvePoint { x: 128.0, y: 170.0 },
            crate::CurvePoint { x: 255.0, y: 255.0 },
        ];
        let base = develop_pixel([0.1; 3], &params(EditRecipe::default()));
        let lifted = develop_pixel([0.1; 3], &params(r));
        assert!(lifted[1] > base[1] * 1.2, "{base:?} {lifted:?}");
        assert!(
            (lifted[0] - lifted[2]).abs() < 1e-4,
            "master curve keeps greys grey"
        );
    }

    #[test]
    fn clarity_and_texture_scale_local_detail() {
        let cam = [0.3, 0.3, 0.3];
        // This pixel is half a stop brighter than its blurred surroundings.
        let lp = 0.3f32.log2();
        let ls = LocalSample {
            clarity_base: lp - 0.5,
            texture_base: lp - 0.5,
            haze: 0.0,
        };
        let base = develop_pixel_local(cam, ls, &params(EditRecipe::default()));
        let more = |r: EditRecipe| develop_pixel_local(cam, ls, &params(r))[1];
        assert!(
            more(EditRecipe {
                clarity: 100.0,
                ..Default::default()
            }) > base[1] + 0.02
        );
        assert!(
            more(EditRecipe {
                clarity: -100.0,
                ..Default::default()
            }) < base[1] - 0.02
        );
        assert!(
            more(EditRecipe {
                texture: 100.0,
                ..Default::default()
            }) > base[1] + 0.02
        );
        // A pixel that matches its surroundings is left alone.
        let flat = LocalSample {
            clarity_base: lp,
            texture_base: lp,
            haze: 0.0,
        };
        let c = develop_pixel_local(
            cam,
            flat,
            &params(EditRecipe {
                clarity: 100.0,
                texture: 100.0,
                ..Default::default()
            }),
        );
        assert!((c[1] - develop_pixel(cam, &params(EditRecipe::default()))[1]).abs() < 1e-5);
    }

    #[test]
    fn dehaze_removes_and_adds_haze() {
        let cam = [0.5, 0.55, 0.6];
        let hazy = LocalSample {
            clarity_base: 0.0,
            texture_base: 0.0,
            haze: 0.45,
        };
        let p0 = params(EditRecipe::default());
        let rgb = [0.5, 0.55, 0.6];
        let base = apply_local(rgb, cam, hazy, &DevelopParams { local_on: true, ..p0 });
        let clear = apply_local(
            rgb,
            cam,
            hazy,
            &params(EditRecipe {
                dehaze: 100.0,
                ..Default::default()
            }),
        );
        let more = apply_local(
            rgb,
            cam,
            hazy,
            &params(EditRecipe {
                dehaze: -100.0,
                ..Default::default()
            }),
        );
        let spread = |c: [f32; 3]| c[2] - c[0];
        assert!(clear[1] < base[1], "dehaze darkens the haze veil");
        assert!(
            spread(clear) > spread(base) * 1.2,
            "and brings back color contrast"
        );
        assert!(spread(more) < spread(base), "negative dehaze washes colors out");
        // No haze, nothing to remove.
        let clean = LocalSample { haze: 0.0, ..hazy };
        let c = apply_local(
            rgb,
            cam,
            clean,
            &params(EditRecipe {
                dehaze: 100.0,
                ..Default::default()
            }),
        );
        assert!((c[1] - rgb[1]).abs() < 1e-6);
    }

    #[test]
    fn local_controls_off_render_like_before() {
        let p = params(EditRecipe::default());
        assert!(!p.local_on);
        let ls = LocalSample {
            clarity_base: -3.0,
            texture_base: 1.0,
            haze: 0.9,
        };
        assert_eq!(
            develop_pixel_local([0.2, 0.3, 0.4], ls, &p),
            develop_pixel([0.2, 0.3, 0.4], &p)
        );
    }

    #[test]
    fn clarity_adds_contrast_to_a_cpu_render() {
        // A gradient frame: Clarity raises local contrast, so neighbouring pixels differ more.
        let f = crate::synthetic::gradient_frame(64, 48);
        let base = render_cpu(&f, &EditRecipe::default());
        let clar = render_cpu(
            &f,
            &EditRecipe {
                clarity: 100.0,
                ..Default::default()
            },
        );
        assert_eq!(base.pixels.len(), clar.pixels.len());
        assert_ne!(base.pixels, clar.pixels);
    }
}
