//! Global tone mapping (process version 1): exposure is applied before, the tone curve after.

use super::params::DevelopParams;
use super::{bell, smoothstep};

/// Gamma used to move luminance into a perceptual domain for tone work.
pub(super) const TONE_GAMMA: f32 = 2.2;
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
