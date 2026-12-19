//! Global tone mapping: exposure is applied before, the tone curve after. One function per
//! process version; [`tone`] picks the one a recipe was made with.

use super::params::DevelopParams;
use super::{bell, smoothstep};
use crate::recipe::ProcessVersion;

/// Gamma used to move luminance into a perceptual domain for tone work.
pub(crate) const TONE_GAMMA: f32 = 2.2;
/// Where the highlight shoulder starts (perceptual domain).
const SHOULDER: f32 = 0.85;

/// Process version 2: how far Blacks at +-100 moves pure black (perceptual), and the top of
/// the range it acts on.
const BLACKS_V2_AMOUNT: f32 = 0.2;
const BLACKS_V2_REACH: f32 = 0.45;
/// Process version 2: how far Whites at +-100 moves the brightest tones, and where it starts.
const WHITES_V2_AMOUNT: f32 = 0.25;
const WHITES_V2_START: f32 = 0.5;

/// The tone function of `p.process`, on perceptual luminance `v` (0 = black, 1 = white).
pub fn tone(v: f32, p: &DevelopParams) -> f32 {
    match p.process {
        ProcessVersion::V1 => tone_v1(v, p),
        ProcessVersion::V2 | ProcessVersion::V3 | ProcessVersion::V4 => tone_v2(v, p),
        ProcessVersion::V5 | ProcessVersion::V6 => tone_v5(v, p),
    }
}

/// Process version 1 tone mapping on perceptual luminance `v` (0 = black, 1 = white).
pub fn tone_v1(v: f32, p: &DevelopParams) -> f32 {
    let mut v = v;
    v += p.shadows * 0.25 * bell(v, 0.25, 0.22);
    v += p.highlights * 0.25 * bell(v, 0.75, 0.22);
    v += p.blacks * 0.08 * (1.0 - smoothstep(0.0, 0.35, v));
    v += p.whites * 0.10 * smoothstep(0.55, 1.0, v);
    v = v.max(0.0);
    v = contrast(v, p.contrast);

    // Soft shoulder rolls highlights into white instead of clipping hard.
    if v > SHOULDER {
        let room = 1.0 - SHOULDER;
        v = SHOULDER + room * (1.0 - (-(v - SHOULDER) / room).exp());
    }
    v
}

/// Process version 2 tone mapping. Shadows, Highlights and Contrast are as in version 1.
/// Blacks moves the black point: -100 crushes the darkest tones to black, +100 lifts black to
/// a matte grey. Whites is stronger, and the shoulder reaches pure white at a finite input,
/// so Whites (or Exposure) can clip on purpose; version 1 only approached white.
pub fn tone_v2(v: f32, p: &DevelopParams) -> f32 {
    tone_v2_rest(shadows_highlights(v, p.shadows, p.highlights), p)
}

/// Process version 5: version 2 without Shadows and Highlights, which the local stage
/// (`develop::local_tone`) applies before this.
pub fn tone_v5(v: f32, p: &DevelopParams) -> f32 {
    tone_v2_rest(v, p)
}

/// The Shadows and Highlights bells of versions 1 to 4 on perceptual luminance `v`. Version 5
/// applies the same bells to the local brightness instead of the pixel.
pub(crate) fn shadows_highlights(v: f32, shadows: f32, highlights: f32) -> f32 {
    let mut v = v;
    v += shadows * 0.25 * bell(v, 0.25, 0.22);
    v += highlights * 0.25 * bell(v, 0.75, 0.22);
    v
}

/// Version 2 after Shadows and Highlights: Blacks, Whites, Contrast and the shoulder.
fn tone_v2_rest(v: f32, p: &DevelopParams) -> f32 {
    let mut v = v;
    // The weight falls from 1 at black to 0 at the reach, slowly enough (slope at most 1.5 /
    // reach) that the result keeps rising with the input for every slider value.
    v += p.blacks * BLACKS_V2_AMOUNT * (1.0 - smoothstep(0.0, BLACKS_V2_REACH, v));
    v += p.whites * WHITES_V2_AMOUNT * smoothstep(WHITES_V2_START, 1.0, v);
    v = v.max(0.0);
    v = contrast(v, p.contrast);

    // Quadratic shoulder: slope 1 where it starts, slope 0 and pure white one room-width
    // past 1.0.
    let room = 1.0 - SHOULDER;
    let x = v - SHOULDER;
    if x >= 2.0 * room {
        1.0
    } else if x > 0.0 {
        SHOULDER + x - x * x / (4.0 * room)
    } else {
        v
    }
}

/// Contrast on the 0..1 part; anything above 1 is carried along unchanged.
fn contrast(v: f32, contrast: f32) -> f32 {
    let base = v.min(1.0);
    let over = v - base;
    let shaped = if contrast >= 0.0 {
        let s = base * base * (3.0 - 2.0 * base);
        base + (s - base) * contrast
    } else {
        0.5 + (base - 0.5) * (1.0 + 0.5 * contrast)
    };
    shaped + over
}
