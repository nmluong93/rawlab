//! Scene statistics from the proxy: what the pipeline sees before tone mapping.

use crate::color;
use crate::develop::{DevelopParams, lens_map};

use super::histogram::LogHistogram;
use super::proxy::AnalysisProxy;

/// A proxy pixel with at least this share of clipped photosites is left out of the
/// highlight statistics: no slider can bring its detail back.
const CLIPPED_PIXEL: f32 = 0.25;
/// Width of the centre weighting (uv units); the centre counts twice, the corners about once.
const CENTER_WIDTH: f32 = 0.3;

/// Linear luminance histograms of the photo at exposure 0, white-balanced and through the
/// color matrix and lens vignetting, as the tone stage would receive it.
pub(crate) struct Scene {
    /// Every pixel, centre-weighted like a matrix meter.
    pub all: LogHistogram,
    /// Pixels that were not clipped on the sensor, centre-weighted.
    pub unclipped: LogHistogram,
}

/// Centre weight for a pixel at source `uv`.
pub(crate) fn center_weight(uv: [f32; 2]) -> f32 {
    let (du, dv) = (uv[0] - 0.5, uv[1] - 0.5);
    1.0 + (-(du * du + dv * dv) / (2.0 * CENTER_WIDTH * CENTER_WIDTH)).exp()
}

/// Linear Rec.2020 for one camera-RGB value under `p`'s white balance and color matrix, at
/// exposure 0, with the white balance clip the pipeline applies.
pub(crate) fn working_rgb(cam: [f32; 3], p: &DevelopParams) -> [f32; 3] {
    let wb = std::array::from_fn(|c| (cam[c] * p.wb[c]).min(1.0));
    color::mul_vec(&p.cam_to_rgb, wb).map(|c| c.max(0.0))
}

pub(crate) fn luma(rgb: [f32; 3]) -> f32 {
    rgb[0] * color::REC2020_LUMA[0] + rgb[1] * color::REC2020_LUMA[1] + rgb[2] * color::REC2020_LUMA[2]
}

impl Scene {
    pub fn measure(proxy: &AnalysisProxy, p: &DevelopParams) -> Self {
        let mut all = LogHistogram::default();
        let mut unclipped = LogHistogram::default();
        for px in &proxy.pixels {
            let gain = if p.lens.on {
                lens_map(&p.lens, px.uv[0], px.uv[1]).1
            } else {
                1.0
            };
            let l = luma(working_rgb(px.cam, p)) * gain;
            let w = center_weight(px.uv);
            all.add(l, w);
            if px.clipped < CLIPPED_PIXEL {
                unclipped.add(l, w);
            }
        }
        Self { all, unclipped }
    }
}
