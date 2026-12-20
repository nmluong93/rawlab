//! Demosaic of sensor data into camera RGB, matching the GPU's half-float base image:
//! bilinear (process versions 1 to 3) or gradient-corrected (version 4 on).

use rayon::prelude::*;

use crate::decode::{RawFrame, SensorLayout};
use crate::recipe::ProcessVersion;

/// How the base image is interpolated from the sensor's color filter mosaic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demosaic {
    /// Average of the same-color photosites in the 3x3 neighbourhood. Soft, with zipper
    /// artifacts and false color on fine detail.
    Bilinear,
    /// Malvar-He-Cutler gradient-corrected linear interpolation (5x5): each missing channel
    /// is the bilinear estimate corrected by the local gradient of the channel that is
    /// there. Sharper, with much less false color, at the same one-pass cost on the GPU.
    GradientCorrected,
}

impl Demosaic {
    /// The demosaic a process version renders with.
    pub const fn for_process(v: ProcessVersion) -> Self {
        match v {
            ProcessVersion::V1 | ProcessVersion::V2 | ProcessVersion::V3 => Self::Bilinear,
            ProcessVersion::V4 | ProcessVersion::V5 | ProcessVersion::V6 => Self::GradientCorrected,
        }
    }

    /// The GPU demosaic shader's mode for an RGB frame (a linear DNG): normalization only.
    pub const RGB_SHADER_MODE: u32 = 2;

    /// The number the GPU demosaic shader branches on.
    pub const fn shader_mode(self) -> u32 {
        match self {
            Self::Bilinear => 0,
            Self::GradientCorrected => 1,
        }
    }
}

/// Demosaic the whole frame with `kind` into normalized camera RGB (before white balance).
/// An RGB frame (a linear DNG) has nothing to interpolate and is only normalized, whatever
/// `kind` is.
pub fn demosaic(frame: &RawFrame, kind: Demosaic) -> Vec<[f32; 3]> {
    if frame.layout == SensorLayout::Rgb {
        return normalize_rgb(frame);
    }
    match kind {
        Demosaic::Bilinear => demosaic_bilinear(frame),
        Demosaic::GradientCorrected => demosaic_gradient_corrected(frame),
    }
}

/// Per-channel gains the gradient-corrected demosaic works under: the as-shot white balance,
/// smallest gain 1. Its cross-channel corrections assume roughly neutral channels, so the
/// mosaic is balanced first and the result divided back, keeping the base image in camera RGB
/// (white balance stays a per-change multiply).
pub fn demosaic_gains(frame: &RawFrame) -> [f32; 3] {
    let wb = frame.as_shot_wb;
    let min = wb.iter().cloned().fold(f32::INFINITY, f32::min);
    if !(min.is_finite() && min > 0.0) || wb.iter().any(|g| !g.is_finite()) {
        return [1.0; 3];
    }
    wb.map(|g| g / min)
}

/// Reflect a coordinate into 0..n, keeping its parity (so the mosaic color stays the same):
/// -1 -> 1, -2 -> 2, n -> n - 2.
fn reflect(i: i64, n: i64) -> i64 {
    if n < 3 {
        return i.clamp(0, n - 1);
    }
    let i = if i < 0 { -i } else { i };
    if i > n - 1 { 2 * (n - 1) - i } else { i }
}

/// Malvar-He-Cutler demosaic (IEEE ICASSP 2004), see [`Demosaic::GradientCorrected`].
pub fn demosaic_gradient_corrected(frame: &RawFrame) -> Vec<[f32; 3]> {
    let (w, h) = (frame.width as i64, frame.height as i64);
    let gains = demosaic_gains(frame);
    // Normalized, balanced sample at a (reflected) position, and its color.
    let at = |x: i64, y: i64| -> f32 {
        let (sx, sy) = (reflect(x, w) as u32, reflect(y, h) as u32);
        let raw = frame.data[(sy as i64 * w + sx as i64) as usize] as f32;
        let black = frame.black_at(sx, sy);
        ((raw - black) / (frame.white - black)).max(0.0) * gains[frame.color_at(sx, sy) as usize]
    };
    let color = |x: i64, y: i64| frame.color_at(reflect(x, w) as u32, reflect(y, h) as u32);
    let mut out = vec![[0.0f32; 3]; (w * h) as usize];
    out.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        let y = y as i64;
        for (x, px) in row.iter_mut().enumerate() {
            let x = x as i64;
            let c = color(x, y);
            let s = |dx: i64, dy: i64| at(x + dx, y + dy);
            let centre = s(0, 0);
            let cross = s(-1, 0) + s(1, 0) + s(0, -1) + s(0, 1);
            let diag = s(-1, -1) + s(1, -1) + s(-1, 1) + s(1, 1);
            let horiz2 = s(-2, 0) + s(2, 0);
            let vert2 = s(0, -2) + s(0, 2);
            // Summed in the same order as the shader, so the two round alike.
            let axis2 = horiz2 + vert2;
            let mut v = [0.0f32; 3];
            v[c as usize] = centre;
            if c == 1 {
                // Green site: red and blue sit either left/right or above/below.
                let along_row =
                    (4.0 * (s(-1, 0) + s(1, 0)) + 5.0 * centre - horiz2 - diag + 0.5 * vert2) / 8.0;
                let along_col =
                    (4.0 * (s(0, -1) + s(0, 1)) + 5.0 * centre - vert2 - diag + 0.5 * horiz2) / 8.0;
                let row_color = color(x + 1, y) as usize;
                v[row_color] = along_row;
                v[2 - row_color] = along_col;
            } else {
                // Red or blue site: green from the cross, the other color from the diagonals.
                v[1] = (4.0 * centre + 2.0 * cross - axis2) / 8.0;
                v[2 - c as usize] = (6.0 * centre + 2.0 * diag - 1.5 * axis2) / 8.0;
            }
            for ch in 0..3 {
                px[ch] = round_to_f16((v[ch] / gains[ch]).max(0.0));
            }
        }
    });
    out
}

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

/// Black and white normalization of an RGB frame into camera RGB (before white balance), as
/// the GPU's mode-2 upload does.
fn normalize_rgb(frame: &RawFrame) -> Vec<[f32; 3]> {
    let range: [f32; 3] = std::array::from_fn(|c| frame.white - frame.black[c]);
    frame
        .data
        .par_chunks_exact(3)
        .map(|px| {
            std::array::from_fn(|c| round_to_f16(((px[c] as f32 - frame.black[c]) / range[c]).max(0.0)))
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::{flat_frame, pattern_frame};

    /// Mean channel spread (max - min) over the interior: false color on a gray image.
    fn false_color(px: &[[f32; 3]], w: usize, h: usize) -> f32 {
        let (mut sum, mut n) = (0.0f32, 0);
        for y in 2..h - 2 {
            for p in &px[y * w + 2..y * w + w - 2] {
                sum +=
                    p.iter().cloned().fold(f32::MIN, f32::max) - p.iter().cloned().fold(f32::MAX, f32::min);
                n += 1;
            }
        }
        sum / n as f32
    }

    /// A slanted gray edge from 0.2 to 0.8, a couple of pixels wide (as a lens draws it).
    fn edge(x: u32, y: u32) -> [f32; 3] {
        let d = (2.0 * x as f32 + y as f32 - 40.5) / 2.0;
        [0.2 + 0.6 / (1.0 + (-d).exp()); 3]
    }

    /// Slanted gray stripes with a 6 pixel period: fine detail near the sensor's limit.
    fn stripes(x: u32, y: u32) -> [f32; 3] {
        let t = (x as f32 + 0.5 * y as f32) * std::f32::consts::TAU / 6.0;
        [0.5 + 0.3 * t.sin(); 3]
    }

    #[test]
    fn an_rgb_frame_is_only_normalized_with_any_demosaic() {
        let f = crate::synthetic::rgb_frame(9, 7, |x, y| [x as f32 / 8.0, 0.5, y as f32 / 6.0]);
        for kind in [Demosaic::Bilinear, Demosaic::GradientCorrected] {
            let px = demosaic(&f, kind);
            assert_eq!(px.len(), 9 * 7);
            for (i, p) in px.iter().enumerate() {
                let (x, y) = ((i % 9) as f32, (i / 9) as f32);
                for (got, want) in p.iter().zip([x / 8.0, 0.5, y / 6.0]) {
                    assert!((got - want).abs() < 1e-3, "{kind:?} at {i}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn old_process_versions_keep_bilinear() {
        assert_eq!(Demosaic::for_process(ProcessVersion::V1), Demosaic::Bilinear);
        assert_eq!(Demosaic::for_process(ProcessVersion::V2), Demosaic::Bilinear);
        assert_eq!(Demosaic::for_process(ProcessVersion::V3), Demosaic::Bilinear);
        assert_eq!(
            Demosaic::for_process(ProcessVersion::V4),
            Demosaic::GradientCorrected
        );
        assert_eq!(Demosaic::Bilinear.shader_mode(), 0);
        assert_eq!(Demosaic::GradientCorrected.shader_mode(), 1);
        assert_eq!(Demosaic::RGB_SHADER_MODE, 2);
    }

    #[test]
    fn gradient_corrected_recovers_flat_color_under_white_balance() {
        let mut f = flat_frame(12, 10, [0.3, 0.5, 0.2]);
        f.as_shot_wb = [2.0, 1.0, 1.6];
        for px in demosaic_gradient_corrected(&f) {
            for (got, want) in px.iter().zip([0.3, 0.5, 0.2]) {
                assert!((got - want).abs() < 1e-3, "{px:?}");
            }
        }
    }

    #[test]
    fn gains_are_as_shot_white_balance_with_smallest_one() {
        let mut f = flat_frame(4, 4, [0.5; 3]);
        f.as_shot_wb = [2.0, 1.0, 1.5];
        assert_eq!(demosaic_gains(&f), [2.0, 1.0, 1.5]);
        f.as_shot_wb = [4.0, 2.0, 3.0];
        assert_eq!(demosaic_gains(&f), [2.0, 1.0, 1.5]);
        f.as_shot_wb = [0.0, 1.0, 1.0];
        assert_eq!(demosaic_gains(&f), [1.0; 3]);
        f.as_shot_wb = [f32::NAN, 1.0, 1.0];
        assert_eq!(demosaic_gains(&f), [1.0; 3]);
    }

    #[test]
    fn reflect_keeps_the_mosaic_color() {
        assert_eq!(reflect(-1, 10), 1);
        assert_eq!(reflect(-2, 10), 2);
        assert_eq!(reflect(10, 10), 8);
        assert_eq!(reflect(11, 10), 7);
        assert_eq!(reflect(4, 10), 4);
        assert_eq!(reflect(-1, 2), 0);
    }

    #[test]
    fn gradient_corrected_has_less_false_color_on_edges_and_fine_detail() {
        for (name, f) in [
            ("edge", pattern_frame(40, 40, edge)),
            ("stripes", pattern_frame(40, 40, stripes)),
        ] {
            let bilinear = false_color(&demosaic_bilinear(&f), 40, 40);
            let corrected = false_color(&demosaic_gradient_corrected(&f), 40, 40);
            assert!(bilinear > 0.002, "{name}: bilinear {bilinear}");
            assert!(
                corrected < bilinear * 0.6,
                "{name}: bilinear {bilinear}, corrected {corrected}"
            );
        }
    }

    #[test]
    fn gradient_corrected_keeps_fine_gray_detail_sharper() {
        // One-pixel gray stripes along y: bilinear smears them, so the green channel keeps
        // less of the stripe contrast.
        let f = pattern_frame(24, 24, |x, _| if x % 4 < 2 { [0.7; 3] } else { [0.3; 3] });
        let contrast = |px: &[[f32; 3]]| {
            let row = &px[12 * 24..13 * 24];
            let g: Vec<f32> = row[4..20].iter().map(|p| p[1]).collect();
            g.iter().cloned().fold(f32::MIN, f32::max) - g.iter().cloned().fold(f32::MAX, f32::min)
        };
        let bilinear = contrast(&demosaic_bilinear(&f));
        let corrected = contrast(&demosaic_gradient_corrected(&f));
        assert!(corrected > bilinear, "bilinear {bilinear}, corrected {corrected}");
    }

    #[test]
    fn demosaic_dispatches_on_kind() {
        let f = pattern_frame(16, 16, edge);
        assert_eq!(demosaic(&f, Demosaic::Bilinear), demosaic_bilinear(&f));
        assert_eq!(
            demosaic(&f, Demosaic::GradientCorrected),
            demosaic_gradient_corrected(&f)
        );
    }
}
