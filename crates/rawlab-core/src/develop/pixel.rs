//! One pixel through the whole per-pixel develop chain, and the full CPU reference render.

use rayon::prelude::*;

use crate::color;
use crate::curve;
use crate::decode::RawFrame;
use crate::recipe::{EditRecipe, ProcessVersion};

use crate::local::{self, LocalSample};

use super::color_adjust::adjust_color;
use super::color_grade::apply_grade;
use super::demosaic::{Demosaic, demosaic};
use super::detail::apply_detail;
use super::effects::apply_effects;
use super::geometry;
use super::highlights;
use super::lens::{lens_map, sample_bilinear};
use super::local_adjust::apply_local;
use super::local_tone::apply_local_tone;
use super::masks::apply_masks;
use super::output::OutputSpace;
use super::params::DevelopParams;
use super::profile::{apply_base_curve, apply_profile_look, apply_profile_table};
use super::tone::{TONE_GAMMA, tone};
use super::view::{ViewOptions, clip_overlay};

/// Develop one demosaiced camera-RGB pixel (normalized 0..1, before white balance) into
/// linear sRGB 0..1.
pub fn develop_pixel(cam: [f32; 3], p: &DevelopParams) -> [f32; 3] {
    develop_pixel_local(cam, LocalSample::default(), p)
}

/// [`develop_pixel`] with the guide values for this pixel, used when Texture, Clarity or
/// Dehaze is set (or, from process version 5, Highlights or Shadows).
pub fn develop_pixel_local(cam: [f32; 3], ls: LocalSample, p: &DevelopParams) -> [f32; 3] {
    develop_pixel_with_gain(cam, ls, 1.0, None, p)
}

/// [`develop_pixel_local`] with a brightness `gain` from lens vignetting correction, and the
/// point `disp` of the upright photo where the masks are summed (`None`: no masks). The masks'
/// ranges look at the pixel as it reaches them. The gain scales like exposure, after the white balance
/// clip, so clipped highlights stay neutral.
fn develop_pixel_with_gain(
    cam: [f32; 3],
    ls: LocalSample,
    gain: f32,
    disp: Option<[f32; 2]>,
    p: &DevelopParams,
) -> [f32; 3] {
    develop_linear(cam, ls, gain, disp, p).map(|c| c.clamp(0.0, 1.0))
}

/// [`develop_pixel_with_gain`] before the clamp: linear sRGB that may lie outside 0..1, for
/// the output stage to clamp in its own space.
fn develop_linear(
    cam: [f32; 3],
    ls: LocalSample,
    gain: f32,
    disp: Option<[f32; 2]>,
    p: &DevelopParams,
) -> [f32; 3] {
    let exposed = apply_profile_table(working_rgb(cam, p), &p.profile).map(|c| c * p.exposure_gain * gain);
    let mut rgb = apply_profile_look(exposed, &p.profile);
    if p.local_on {
        if p.process.local_highlights_shadows() {
            rgb = apply_local_tone(rgb, cam, ls, p);
        }
        rgb = apply_local(rgb, cam, ls, p);
    }
    if let (true, Some(d)) = (p.masks.on(), disp) {
        rgb = apply_masks(
            rgb,
            cam,
            ls,
            &p.masks.sum_at(d, rgb, &p.rgb_to_out),
            p.exposure_gain,
        );
    }

    let l = luma(rgb);
    let v = l.max(0.0).powf(1.0 / TONE_GAMMA);
    let l2 = apply_base_curve(tone(v, p), &p.profile).max(0.0).powf(TONE_GAMMA);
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
    if p.grade.on {
        out = apply_grade(out, &p.grade);
    }
    out
}

/// White balance (with the process version's handling of clipped highlights, so they stay
/// neutral instead of turning pink) and the color matrix: linear Rec.2020 at exposure 0. Auto
/// measures the photo with this too.
pub(crate) fn working_rgb(cam: [f32; 3], p: &DevelopParams) -> [f32; 3] {
    let wb = match p.process {
        ProcessVersion::V1 | ProcessVersion::V2 => highlights::clip(cam, p.wb),
        ProcessVersion::V3 | ProcessVersion::V4 | ProcessVersion::V5 | ProcessVersion::V6 => {
            highlights::reconstruct(cam, p.wb)
        }
    };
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

/// Full CPU reference render: demosaic, develop, crop, orient, encode to 8-bit sRGB.
pub fn render_cpu(frame: &RawFrame, recipe: &EditRecipe) -> Rgb8Image {
    render_cpu_view(frame, recipe, &ViewOptions::default())
}

/// [`render_cpu`] of the part of the picture `view.window` covers, at full resolution (one
/// output pixel per cropped-picture pixel), with the preview's clipping overlay when asked.
pub fn render_cpu_view(frame: &RawFrame, recipe: &EditRecipe, view: &ViewOptions) -> Rgb8Image {
    render_cpu_params(frame, DevelopParams::resolve(frame, recipe), view)
}

/// [`render_cpu`] into an export color space `space`.
pub fn render_cpu_in(frame: &RawFrame, recipe: &EditRecipe, space: OutputSpace) -> Rgb8Image {
    let p = DevelopParams::resolve(frame, recipe).in_space(space);
    render_cpu_params(frame, p, &ViewOptions::default())
}

fn render_cpu_params(frame: &RawFrame, p: DevelopParams, view: &ViewOptions) -> Rgb8Image {
    let cam = demosaic(frame, Demosaic::for_process(p.process));
    let guides = p
        .needs_guides()
        .then(|| local::build_guides(&cam, frame.width, frame.height, frame.as_shot_wb));
    let (sw, sh) = (frame.width, frame.height);
    let win = view.window;
    let (ow, oh) = (
        (((win[2] - win[0]) * p.output_size.0 as f32).round() as u32).max(1),
        (((win[3] - win[1]) * p.output_size.1 as f32).round() as u32).max(1),
    );
    let to_display = geometry::compose(&p.geometry, &geometry::window(win));
    // Without lens corrections or a crop every output pixel centre lands on a sensor pixel
    // centre; otherwise filter like the GPU does.
    let filtered = p.lens.on || p.geometry != geometry::IDENTITY || p.spots.on();
    let m = frame.orientation.display_to_source();
    let to_source = |d: [f32; 2]| {
        [
            m[0][0] * d[0] + m[0][1] * d[1] + m[0][2],
            m[1][0] * d[0] + m[1][1] * d[1] + m[1][2],
        ]
    };
    let sample = |uv: [f32; 2]| -> [f32; 3] { std::array::from_fn(|c| sample_bilinear(&cam, sw, sh, uv, c)) };
    // The camera-RGB value at a point of the upright photo, with sharpening and noise
    // reduction, its guide position and its lens vignetting gain.
    let read = |d: [f32; 2], filtered: bool| -> ([f32; 3], [f32; 2], f32) {
        let [su, sv] = to_source(d);
        let (px, guide_uv, gain) = if p.lens.on {
            // Lens corrections move where each channel is read.
            let (uv, gain) = lens_map(&p.lens, su, sv);
            let px = std::array::from_fn(|c| sample_bilinear(&cam, sw, sh, uv[c], c));
            (px, uv[1], gain)
        } else if filtered {
            (sample([su, sv]), [su, sv], 1.0)
        } else {
            let sx = ((su * sw as f32) as u32).min(sw - 1);
            let sy = ((sv * sh as f32) as u32).min(sh - 1);
            (cam[(sy * sw + sx) as usize], [su, sv], 1.0)
        };
        let px = if p.detail.on() {
            let texel = [1.0 / sw as f32, 1.0 / sh as f32];
            let chroma = match &guides {
                Some(g) if p.detail.color_coarse > 0.0 => [
                    local::sample(&g.chroma, guide_uv[0], guide_uv[1], 0),
                    local::sample(&g.chroma, guide_uv[0], guide_uv[1], 1),
                ],
                _ => [0.0; 2],
            };
            apply_detail(sample, guide_uv, texel, px, chroma, &p.detail)
        } else {
            px
        };
        (px, guide_uv, gain)
    };
    // A spot's ring sample: the base averaged over 4x4 pixels around a point (the GPU reads
    // two mip levels up), through the lens geometry, with vignetting.
    let ring = |d: [f32; 2]| -> [f32; 3] {
        let [su, sv] = to_source(d);
        let (uv, gain) = if p.lens.on {
            let (uv, gain) = lens_map(&p.lens, su, sv);
            (uv[1], gain)
        } else {
            ([su, sv], 1.0)
        };
        let mut sum = [0.0f32; 3];
        for j in 0..4 {
            for i in 0..4 {
                let q = [
                    uv[0] + (i as f32 - 1.5) / sw as f32,
                    uv[1] + (j as f32 - 1.5) / sh as f32,
                ];
                let s = sample(q);
                for c in 0..3 {
                    sum[c] += s[c];
                }
            }
        }
        sum.map(|c| c / 16.0 * gain)
    };
    let mut pixels = vec![0u8; (ow * oh * 3) as usize];
    pixels
        .par_chunks_mut((ow * 3) as usize)
        .enumerate()
        .for_each(|(oy, row)| {
            for ox in 0..ow {
                // Map pixel centres through crop, then the orientation transform.
                let u = (ox as f32 + 0.5) / ow as f32;
                let v = (oy as f32 + 0.5) / oh as f32;
                let d = geometry::apply(&to_display, u, v);
                let i = (ox * 3) as usize;
                if !geometry::on_photo(d) {
                    row[i..i + 3].fill(0);
                    continue;
                }
                let (px, guide_uv, gain) = read(d, filtered);
                let px = if p.spots.on() {
                    let full = |q: [f32; 2]| {
                        let (px, _, g) = read(q, true);
                        px.map(|c| c * g)
                    };
                    p.spots.apply(d, px, gain, full, ring)
                } else {
                    px
                };
                let ls = guides
                    .as_ref()
                    .map(|g| local::sample_guides(g, guide_uv[0], guide_uv[1]))
                    .unwrap_or_default();
                let lin = develop_linear(px, ls, gain, Some(d), &p);
                let effects = |v: [f32; 3]| apply_effects(v, d, &p.effects);
                let mut out = p.output.finish(lin, p.effects.on().then_some(&effects as _));
                if view.show_clipping {
                    out = clip_overlay(out);
                }
                for c in 0..3 {
                    row[i + c] = (p.output.encode(out[c]) * 255.0 + 0.5) as u8;
                }
            }
        });
    Rgb8Image {
        width: ow,
        height: oh,
        pixels,
    }
}
