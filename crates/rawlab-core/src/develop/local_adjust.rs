//! Texture, Clarity and Dehaze (process version 1): local adjustments that read the guide
//! images built in [`crate::local`].

use crate::color;
use crate::local::{self, LocalSample};

use super::params::DevelopParams;
use super::tone::TONE_GAMMA;

/// Local detail gain of Clarity and Texture at 100 (detail is multiplied by 1 + this).
pub(super) const CLARITY_STRENGTH: f32 = 0.7;
pub(super) const TEXTURE_STRENGTH: f32 = 0.6;
/// Largest local brightness change from Clarity and Texture together, in stops.
const LOCAL_LIMIT_STOPS: f32 = 2.0;
/// How much haze Dehaze at 100 removes (fraction of the estimated haze), and the least
/// transmission it leaves, so dense haze is not pushed to black.
const DEHAZE_STRENGTH: f32 = 0.9;
const DEHAZE_MIN_T: f32 = 0.2;
/// Negative Dehaze blends toward this grey, by up to this much.
const ADD_HAZE_GREY: f32 = 0.8;
const ADD_HAZE_STRENGTH: f32 = 0.5;

/// Texture, Clarity and Dehaze on linear Rec.2020 `rgb` (after exposure). `cam` is the same
/// pixel before white balance, which the guides were built from.
pub fn apply_local(rgb: [f32; 3], cam: [f32; 3], ls: LocalSample, p: &DevelopParams) -> [f32; 3] {
    let amounts = LocalDetail {
        texture: p.texture,
        clarity: p.clarity,
        dehaze: p.dehaze,
    };
    local_detail(rgb, cam, ls, amounts, p.exposure_gain)
}

/// Texture and Clarity as detail gains (strength already applied) and Dehaze (-1..1).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct LocalDetail {
    pub texture: f32,
    pub clarity: f32,
    pub dehaze: f32,
}

/// The math of [`apply_local`], shared with the masks. `exposure_gain` scales the haze
/// estimate the way exposure scales the picture.
pub(super) fn local_detail(
    rgb: [f32; 3],
    cam: [f32; 3],
    ls: LocalSample,
    d: LocalDetail,
    exposure_gain: f32,
) -> [f32; 3] {
    let g = local::GUIDE_LUMA;
    let lp = (cam[0] * g[0] + cam[1] * g[1] + cam[2] * g[2])
        .max(local::LOG_FLOOR)
        .log2();
    let y =
        rgb[0] * color::REC2020_LUMA[0] + rgb[1] * color::REC2020_LUMA[1] + rgb[2] * color::REC2020_LUMA[2];
    let v = y.max(0.0).powf(1.0 / TONE_GAMMA).min(1.0);
    // Clarity works mostly on midtones; Texture reaches further into shadows and highlights.
    let mid = 4.0 * v * (1.0 - v);
    let stops = (d.clarity * (lp - ls.clarity_base) * mid
        + d.texture * (lp - ls.texture_base) * (0.5 + 0.5 * mid))
        .clamp(-LOCAL_LIMIT_STOPS, LOCAL_LIMIT_STOPS);
    let mut rgb = rgb.map(|c| c * stops.exp2());

    // Dehaze inverts the haze model I = J t + A (1 - t) with airlight A = 1 and the haze
    // amount taken from the blurred dark channel. Negative values add haze instead.
    let haze = (ls.haze * exposure_gain).clamp(0.0, 1.0);
    if d.dehaze > 0.0 {
        let t = (1.0 - DEHAZE_STRENGTH * d.dehaze * haze).max(DEHAZE_MIN_T);
        rgb = rgb.map(|c| ((c - (1.0 - t)) / t).max(0.0));
    } else if d.dehaze < 0.0 {
        let k = -d.dehaze * ADD_HAZE_STRENGTH;
        rgb = rgb.map(|c| c + (ADD_HAZE_GREY - c) * k);
    }
    rgb
}
