//! Auto white balance: a gray-world estimate (geometric mean, each vote bounded) that trusts
//! near-neutral pixels most.

use crate::color;
use crate::decode::RawFrame;
use crate::recipe::{WhiteBalance, limits};

use super::proxy::AnalysisProxy;
use super::scene::center_weight;

/// Pixels whose green is darker than this (normalized) carry mostly noise; clipped ones lost
/// their color.
const MIN_LEVEL: f32 = 0.01;
/// Largest say one pixel has (natural log of its red/green or blue/green ratio, away from the
/// current estimate), so noisy near-zero channels and strongly colored areas cannot outvote
/// the rest of the photo.
const VOTE_LIMIT: f32 = 1.0;
const MAX_CLIPPED: f32 = 0.01;
/// Saturation (max - min) / max at which a pixel's vote halves. Soft on purpose: a photo with
/// no neutral surfaces then stays close to plain gray world instead of drifting.
const NEUTRAL_WIDTH: f32 = 0.2;
/// Refinements after the plain gray-world start.
const ROUNDS: usize = 4;
/// Least share of the proxy that must qualify, or Auto keeps As Shot.
const MIN_SHARE: f32 = 0.05;

/// Temperature and tint that make the photo's average near-neutral color neutral, or `None`
/// when too little of the photo can be trusted (the recipe should then stay as it is).
pub fn auto_white_balance(proxy: &AnalysisProxy, frame: &RawFrame) -> Option<WhiteBalance> {
    let usable: Vec<_> = proxy
        .pixels
        .iter()
        .filter(|px| px.clipped < MAX_CLIPPED && px.cam[1] > MIN_LEVEL)
        .collect();
    if usable.is_empty() || (usable.len() as f32) < MIN_SHARE * proxy.pixels.len() as f32 {
        return None;
    }
    let cam_to_rgb = color::cam_to_rec2020(&frame.xyz_to_cam);
    // Start from plain gray world (all votes equal), then let near-neutral pixels count more
    // under the current estimate, so a big sky or lawn does not pull the result.
    let mut mult = [1.0f32; 3];
    for round in 0..=ROUNDS {
        // Current estimate of the light's red/green and blue/green ratios, in log.
        let est = mult.map(|m| -m.ln());
        let (mut sum, mut weight) = ([0.0f64; 3], 0.0f64);
        for px in &usable {
            let mut w = center_weight(px.uv);
            if round > 0 {
                let rgb = color::mul_vec(&cam_to_rgb, std::array::from_fn(|c| px.cam[c] * mult[c]));
                let max = rgb.iter().cloned().fold(f32::MIN, f32::max).max(1e-6);
                let min = rgb.iter().cloned().fold(f32::MAX, f32::min);
                let sat = ((max - min) / max).clamp(0.0, 1.0);
                w /= 1.0 + (sat / NEUTRAL_WIDTH).powi(2);
            }
            // Log ratios to green: each pixel votes by its color, whatever its brightness, and
            // by at most VOTE_LIMIT away from the current estimate.
            let g = px.cam[1].ln();
            for c in [0, 2] {
                let ratio = px.cam[c].max(1e-6).ln() - g;
                let vote = est[c] + (ratio - est[c]).clamp(-VOTE_LIMIT, VOTE_LIMIT);
                sum[c] += (w * vote) as f64;
            }
            weight += w as f64;
        }
        if weight <= 0.0 {
            return None;
        }
        let mean = sum.map(|s| s / weight);
        mult = [(-mean[0]).exp() as f32, 1.0, (-mean[2]).exp() as f32];
    }
    let (temperature, tint) = color::temp_tint_from_multipliers(&frame.xyz_to_cam, mult);
    if !temperature.is_finite() || !tint.is_finite() {
        return None;
    }
    Some(WhiteBalance::Custom {
        temperature: temperature
            .clamp(limits::TEMPERATURE.0, limits::TEMPERATURE.1)
            .round(),
        tint: tint.clamp(limits::TINT.0, limits::TINT.1).round(),
    })
}
