//! Auto Vibrance and Saturation: how colorful the photo already is after the tone sliders.

use crate::color;
use crate::develop::{DevelopParams, develop_pixel};

use super::proxy::AnalysisProxy;

/// Mean Oklab chroma of midtone pixels at which a photo needs no color boost.
const RICH_CHROMA: f32 = 0.10;
/// Below this mean chroma Saturation also gets a small push.
const MUTED_CHROMA: f32 = 0.06;
/// Only every n-th proxy pixel is developed: plenty for a mean, and keeps Auto quick.
const STRIDE: usize = 4;

/// Mean Oklab chroma of the midtones of the developed proxy under `p`.
pub(super) fn mean_chroma(proxy: &AnalysisProxy, p: &DevelopParams) -> Option<f32> {
    let (mut sum, mut n) = (0.0f32, 0u32);
    for px in proxy.pixels.iter().step_by(STRIDE) {
        let [l, a, b] = color::srgb_to_oklab(develop_pixel(px.cam, p));
        // Skip near black and near white, where chroma says little about the photo.
        if (0.25..0.95).contains(&l) {
            sum += (a * a + b * b).sqrt();
            n += 1;
        }
    }
    (n > 0).then(|| sum / n as f32)
}

/// Vibrance and Saturation for a photo whose midtones have mean chroma `chroma`.
pub(super) fn vibrance_saturation(chroma: f32) -> (f32, f32) {
    let vibrance = ((RICH_CHROMA - chroma) * 400.0).clamp(0.0, 30.0).round();
    let saturation = ((MUTED_CHROMA - chroma) * 200.0).clamp(0.0, 8.0).round();
    (vibrance, saturation)
}
