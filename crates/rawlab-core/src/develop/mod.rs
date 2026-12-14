//! Develop math and the CPU reference pipeline.
//!
//! The GPU shaders in `rawlab-gpu` implement exactly the same steps. The CPU version is the
//! specification: it is used in tests and as a fallback, and GPU output must match it.
//!
//! One module per stage, in pipeline order, each matching a block of `develop.wgsl`:
//! `params` (recipe to numbers, dispatched on process version), `demosaic`, `lens` (distortion,
//! chromatic aberration and vignetting), `local_adjust`
//! (Texture, Clarity, Dehaze), `tone`, `color_adjust`, and `pixel` (the chain for one pixel and the full CPU render).

mod color_adjust;
mod demosaic;
mod lens;
mod local_adjust;
mod params;
mod pixel;
mod tone;

pub use color_adjust::{HSL_CENTERS_DEG, adjust_color, hsl_weights, sin_cos_small};
pub use demosaic::{demosaic_bilinear, round_to_f16};
pub(crate) use lens::lens_map;
pub use lens::{LENS_TABLE, LensParams};
pub use local_adjust::apply_local;
pub use params::{DevelopParams, as_shot_temp_tint};
pub use pixel::{Rgb8Image, develop_pixel, develop_pixel_local, render_cpu};
pub(crate) use pixel::{luma, working_rgb};
pub(crate) use tone::TONE_GAMMA;
pub use tone::tone_v1;

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn bell(x: f32, center: f32, width: f32) -> f32 {
    let d = (x - center) / width;
    (-d * d).exp()
}

#[cfg(test)]
mod tests;
