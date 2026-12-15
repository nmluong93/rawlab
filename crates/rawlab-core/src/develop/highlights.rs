//! Highlight reconstruction (process version 3): what white balance does with channels the
//! sensor clipped.
//!
//! Version 1 and 2 clip every white-balanced channel at 1.0, the level where the channel with
//! the smallest gain (usually green) clips. That keeps clipped highlights neutral, but it also
//! throws away up to a stop of real red and blue data (their gains are about 2), so pulling
//! Exposure or Highlights down only turns bright skies and skin grey and flat.
//!
//! Version 3 keeps every channel's real value up to its own clip level, and blends a pixel
//! toward neutral only as its channels near the sensor's clip. There a clipped channel's true
//! value is unknown, and leaving it would turn highlights pink or magenta.

use super::smoothstep;

/// Sensor level (0..1 after black and white normalization, before white balance) where the
/// blend toward neutral starts, and where it is complete.
pub(crate) const RECOVERY_START: f32 = 0.85;
pub(crate) const RECOVERY_FULL: f32 = 0.97;

/// White-balanced camera RGB for one pixel: `cam` (normalized sensor values) times `wb`. Each
/// channel keeps its value; a pixel whose brightest channel nears clipping blends toward
/// neutral at the level of its brightest balanced channel.
pub(crate) fn reconstruct(cam: [f32; 3], wb: [f32; 3]) -> [f32; 3] {
    let b: [f32; 3] = std::array::from_fn(|c| cam[c] * wb[c]);
    let near_clip = cam[0].max(cam[1]).max(cam[2]);
    let k = smoothstep(RECOVERY_START, RECOVERY_FULL, near_clip);
    let m = b[0].max(b[1]).max(b[2]);
    b.map(|v| v + k * (m - v))
}

/// Version 1 and 2: every balanced channel clipped at 1.0.
pub(crate) fn clip(cam: [f32; 3], wb: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|c| (cam[c] * wb[c]).min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WB: [f32; 3] = [2.1, 1.0, 1.6];

    #[test]
    fn unclipped_pixels_are_plain_white_balance() {
        let cam = [0.3, 0.5, 0.2];
        assert_eq!(reconstruct(cam, WB), [0.3 * 2.1, 0.5, 0.2 * 1.6]);
    }

    #[test]
    fn red_and_blue_keep_their_data_above_the_green_clip() {
        // Bright but unclipped: version 2 cut red and blue to 1.0, version 3 keeps them.
        let cam = [0.7, 0.6, 0.65];
        let r = reconstruct(cam, WB);
        assert!((r[0] - 1.47).abs() < 1e-5 && (r[2] - 1.04).abs() < 1e-5, "{r:?}");
        assert_eq!(clip(cam, WB)[0], 1.0);
        // So Exposure -1 still shows a difference between them.
        assert!(r[0] / 2.0 < 1.0 && r[0] / 2.0 > r[2] / 2.0);
    }

    #[test]
    fn clipped_pixels_turn_neutral_not_magenta() {
        // Green clipped, red and blue past it after white balance: version 2 would be
        // magenta-free only because it clips everything at 1; version 3 must stay neutral too.
        let r = reconstruct([0.9, 1.0, 0.8], WB);
        assert!((r[0] - r[1]).abs() < 1e-5 && (r[1] - r[2]).abs() < 1e-5, "{r:?}");
        assert!(r[1] >= 1.0);
    }

    #[test]
    fn the_blend_rises_smoothly_with_the_clip() {
        // The same color getting brighter: its saturation only falls, and reaches neutral at
        // the clip.
        let mut last = f32::INFINITY;
        for i in 0..=20 {
            let s = 0.8 + i as f32 * 0.01;
            let r = reconstruct([0.3 * s, s, 0.3 * s], WB);
            let max = r[0].max(r[1]).max(r[2]);
            let rel = (max - r[0].min(r[1]).min(r[2])) / max;
            assert!(rel <= last + 1e-5, "at {s}: {rel} > {last}");
            last = rel;
        }
        assert!(last.abs() < 1e-5);
    }
}
