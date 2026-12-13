//! Color mixer, vibrance and saturation (process version 1), in Oklab LCh.

use crate::color;

use super::params::DevelopParams;
use super::{bell, smoothstep};

/// Hue (degrees, Oklab LCh) at the centre of each color mixer range: red, orange, yellow, green,
/// aqua, blue, purple, magenta. These are the hues of the matching pure sRGB colors.
pub const HSL_CENTERS_DEG: [f32; 8] = [29.0, 56.0, 110.0, 142.0, 195.0, 264.0, 295.0, 328.0];

/// How far a hue slider at 100 moves a color toward its neighbour range, as a fraction of the gap.
pub(super) const HSL_HUE_REACH: f32 = 0.75;
/// Luminance change of a color mixer luminance slider at 100 (fraction of Oklab L).
const HSL_LUM_STRENGTH: f32 = 0.5;
/// Chroma (Oklab) at which a color counts as fully colored for the luminance sliders.
const HSL_LUM_CHROMA: f32 = 0.1;
/// Chroma above which vibrance stops boosting (Oklab).
const VIBRANCE_CHROMA: f32 = 0.25;
/// Skin hue (degrees) that positive vibrance protects, and how wide the protection is.
const SKIN_HUE_DEG: f32 = 60.0;
const SKIN_WIDTH_DEG: f32 = 25.0;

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
