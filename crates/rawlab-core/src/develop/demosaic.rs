//! Bilinear demosaic of sensor data into camera RGB, matching the GPU's half-float base image.

use rayon::prelude::*;

use crate::decode::RawFrame;

/// Bilinear demosaic of the whole frame into normalized camera RGB (before white balance).
///
/// For each output pixel and channel, averages the same-color photosites in its 3x3
/// neighbourhood. For a standard Bayer tile this is exactly bilinear interpolation.
pub fn demosaic_bilinear(frame: &RawFrame) -> Vec<[f32; 3]> {
    let (w, h) = (frame.width as i64, frame.height as i64);
    let mut out = vec![[0.0f32; 3]; (w * h) as usize];
    out.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        let y = y as i64;
        for (x, px) in row.iter_mut().enumerate() {
            let x = x as i64;
            let mut sum = [0.0f32; 3];
            let mut cnt = [0u32; 3];
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let sx = (x + dx).clamp(0, w - 1) as u32;
                    let sy = (y + dy).clamp(0, h - 1) as u32;
                    let c = frame.color_at(sx, sy) as usize;
                    let raw = frame.data[(sy as i64 * w + sx as i64) as usize] as f32;
                    let black = frame.black_at(sx, sy);
                    sum[c] += ((raw - black) / (frame.white - black)).max(0.0);
                    cnt[c] += 1;
                }
            }
            for c in 0..3 {
                px[c] = round_to_f16(if cnt[c] > 0 { sum[c] / cnt[c] as f32 } else { 0.0 });
            }
        }
    });
    out
}

/// Round to the nearest half-float value (10-bit mantissa, round half to even). The GPU keeps
/// the demosaiced image in a half-float texture; doing the same here keeps the reference in step,
/// because strong color edits amplify the rounding difference past the test tolerance.
/// Values are 0..~1, so the half-float subnormal and overflow ranges do not come up.
pub fn round_to_f16(x: f32) -> f32 {
    let bits = x.to_bits();
    let lsb = (bits >> 13) & 1;
    let rounded = bits.wrapping_add(0x0FFF + lsb) & !0x1FFF;
    f32::from_bits(rounded)
}
