//! One pixel through the whole per-pixel develop chain, and the full CPU reference render.

use rayon::prelude::*;

use crate::color;
use crate::curve;
use crate::decode::RawFrame;
use crate::recipe::EditRecipe;

use crate::local::{self, LocalSample};

use super::color_adjust::adjust_color;
use super::demosaic::demosaic_bilinear;
use super::lens::{lens_map, sample_bilinear};
use super::local_adjust::apply_local;
use super::params::DevelopParams;
use super::tone::{TONE_GAMMA, tone_v1};

/// Develop one demosaiced camera-RGB pixel (normalized 0..1, before white balance) into
/// linear sRGB 0..1.
pub fn develop_pixel(cam: [f32; 3], p: &DevelopParams) -> [f32; 3] {
    develop_pixel_local(cam, LocalSample::default(), p)
}

/// [`develop_pixel`] with the guide values for this pixel, used when Texture, Clarity or
/// Dehaze is set.
pub fn develop_pixel_local(cam: [f32; 3], ls: LocalSample, p: &DevelopParams) -> [f32; 3] {
    develop_pixel_with_gain(cam, ls, 1.0, p)
}

/// [`develop_pixel_local`] with a brightness `gain` from lens vignetting correction. The gain
/// scales like exposure, after the white balance clip, so clipped highlights stay neutral.
fn develop_pixel_with_gain(cam: [f32; 3], ls: LocalSample, gain: f32, p: &DevelopParams) -> [f32; 3] {
    let mut rgb = working_rgb(cam, p).map(|c| c * p.exposure_gain * gain);
    if p.local_on {
        rgb = apply_local(rgb, cam, ls, p);
    }

    let l = luma(rgb);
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

/// White balance (clipped, so saturated highlights stay neutral instead of turning pink) and
/// the color matrix: linear Rec.2020 at exposure 0. Auto measures the photo with this too.
pub(crate) fn working_rgb(cam: [f32; 3], p: &DevelopParams) -> [f32; 3] {
    let wb = std::array::from_fn(|c| (cam[c] * p.wb[c]).min(1.0));
    color::mul_vec(&p.cam_to_rgb, wb).map(|c| c.max(0.0))
}

/// Rec.2020 luminance, which the tone stage works on.
pub(crate) fn luma(rgb: [f32; 3]) -> f32 {
    rgb[0] * color::REC2020_LUMA[0] + rgb[1] * color::REC2020_LUMA[1] + rgb[2] * color::REC2020_LUMA[2]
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
                let (px, guide_uv, gain) = if p.lens.on {
                    // Lens corrections move where each channel is read: filter like the GPU.
                    let (uv, gain) = lens_map(&p.lens, su, sv);
                    let px = std::array::from_fn(|c| sample_bilinear(&cam, sw, sh, uv[c], c));
                    (px, uv[1], gain)
                } else {
                    let sx = ((su * sw as f32) as u32).min(sw - 1);
                    let sy = ((sv * sh as f32) as u32).min(sh - 1);
                    (cam[(sy * sw + sx) as usize], [su, sv], 1.0)
                };
                let ls = guides
                    .as_ref()
                    .map(|(c, t)| local::sample_guides(c, t, guide_uv[0], guide_uv[1]))
                    .unwrap_or_default();
                let out = develop_pixel_with_gain(px, ls, gain, &p);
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
