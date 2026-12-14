//! White balance tools: the light-source presets, and the eyedropper, which finds the
//! temperature and tint that make a clicked spot neutral. The spot is read from the
//! demosaiced camera RGB (before white balance); the GPU reads the same block of its base
//! image, and [`sample_block`] is the CPU twin of that read.

use crate::color::{Mat3, temp_tint_from_multipliers};
use crate::decode::Orientation;
use crate::recipe::{Crop, WhiteBalance, limits};

use super::geometry::{apply, crop_to_display, on_photo};

/// Half the side of the eyedropper's block: 9 x 9 sensor pixels are averaged, enough to
/// smooth noise while staying on a small grey patch.
pub const EYEDROPPER_HALF: u32 = 4;

/// Lightroom's white balance presets for raw files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WbPreset {
    Daylight,
    Cloudy,
    Shade,
    Tungsten,
    Fluorescent,
    Flash,
}

impl WbPreset {
    pub const ALL: [WbPreset; 6] = [
        WbPreset::Daylight,
        WbPreset::Cloudy,
        WbPreset::Shade,
        WbPreset::Tungsten,
        WbPreset::Fluorescent,
        WbPreset::Flash,
    ];

    pub fn label(self) -> &'static str {
        match self {
            WbPreset::Daylight => "Daylight",
            WbPreset::Cloudy => "Cloudy",
            WbPreset::Shade => "Shade",
            WbPreset::Tungsten => "Tungsten",
            WbPreset::Fluorescent => "Fluorescent",
            WbPreset::Flash => "Flash",
        }
    }

    /// Temperature (K) and tint.
    pub fn temp_tint(self) -> (f32, f32) {
        match self {
            WbPreset::Daylight => (5500.0, 10.0),
            WbPreset::Cloudy => (6500.0, 10.0),
            WbPreset::Shade => (7500.0, 10.0),
            WbPreset::Tungsten => (2850.0, 0.0),
            WbPreset::Fluorescent => (3800.0, 21.0),
            WbPreset::Flash => (5500.0, 0.0),
        }
    }

    pub fn white_balance(self) -> WhiteBalance {
        let (temperature, tint) = self.temp_tint();
        WhiteBalance::Custom { temperature, tint }
    }

    /// The preset a white balance is set to, if it is exactly one.
    pub fn of(wb: &WhiteBalance) -> Option<WbPreset> {
        Self::ALL.into_iter().find(|p| p.white_balance() == *wb)
    }
}

/// Where a point of the cropped picture (0..1 each way) lies on the sensor image (0..1),
/// or `None` when it is off the photo (the black corners of a straightened crop).
pub fn picture_to_source(
    orientation: Orientation,
    display: (u32, u32),
    crop: &Crop,
    point: (f32, f32),
) -> Option<[f32; 2]> {
    let d = apply(&crop_to_display(crop, display), point.0, point.1);
    if !on_photo(d) {
        return None;
    }
    let m = orientation.display_to_source();
    Some([
        m[0][0] * d[0] + m[0][1] * d[1] + m[0][2],
        m[1][0] * d[0] + m[1][1] * d[1] + m[1][2],
    ])
}

/// The block of sensor pixels the eyedropper averages around `uv`: `(x, y, width, height)`,
/// `2 * half + 1` pixels a side, moved inside the image at its edges.
pub fn sample_rect(size: (u32, u32), uv: [f32; 2], half: u32) -> (u32, u32, u32, u32) {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let side = |n: u32| (2 * half + 1).min(n);
    let (bw, bh) = (side(w), side(h));
    let start = |c: f32, n: u32, b: u32| {
        let centre = (c.clamp(0.0, 1.0) * n as f32).floor() as i64;
        (centre - (b / 2) as i64).clamp(0, (n - b) as i64) as u32
    };
    (start(uv[0], w, bw), start(uv[1], h, bh), bw, bh)
}

/// Average camera RGB of the [`sample_rect`] block of a demosaiced image (`width` wide).
pub fn sample_block(rgb: &[[f32; 3]], size: (u32, u32), uv: [f32; 2], half: u32) -> [f32; 3] {
    let (x0, y0, bw, bh) = sample_rect(size, uv, half);
    let mut sum = [0.0f64; 3];
    for y in y0..y0 + bh {
        for x in x0..x0 + bw {
            let p = rgb[(y * size.0 + x) as usize];
            for c in 0..3 {
                sum[c] += p[c] as f64;
            }
        }
    }
    let n = (bw * bh) as f64;
    sum.map(|s| (s / n) as f32)
}

/// The temperature and tint that make camera RGB `cam` neutral, within the slider ranges.
/// `None` for a spot too dark or clipped to say anything about the light.
pub fn neutral_temp_tint(xyz_to_cam: &Mat3, cam: [f32; 3]) -> Option<(f32, f32)> {
    const DARK: f32 = 1e-3;
    const CLIPPED: f32 = 0.98;
    if cam.iter().any(|&c| !(DARK..CLIPPED).contains(&c)) {
        return None;
    }
    let mult = [cam[1] / cam[0], 1.0, cam[1] / cam[2]];
    let (k, tint) = temp_tint_from_multipliers(xyz_to_cam, mult);
    Some((
        k.clamp(limits::TEMPERATURE.0, limits::TEMPERATURE.1),
        tint.clamp(limits::TINT.0, limits::TINT.1),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::{self, cct_to_xyz, mul_vec};

    fn xyz_to_cam() -> Mat3 {
        color::invert3(&color::REC2020_TO_XYZ).expect("invertible")
    }

    #[test]
    fn presets_round_trip_and_stay_in_range() {
        for p in WbPreset::ALL {
            let (k, t) = p.temp_tint();
            assert!((limits::TEMPERATURE.0..=limits::TEMPERATURE.1).contains(&k));
            assert!((limits::TINT.0..=limits::TINT.1).contains(&t));
            assert_eq!(WbPreset::of(&p.white_balance()), Some(p), "{}", p.label());
        }
        assert_eq!(WbPreset::of(&WhiteBalance::AsShot), None);
    }

    #[test]
    fn a_grey_lit_by_a_known_light_reads_back_that_light() {
        let m = xyz_to_cam();
        for kelvin in [3000.0, 5000.0, 7500.0] {
            let xyz = cct_to_xyz(kelvin);
            let cam = mul_vec(&m, xyz);
            let peak = cam.iter().cloned().fold(0.0, f32::max);
            let grey = cam.map(|c| c / peak * 0.4);
            let (k, tint) = neutral_temp_tint(&m, grey).expect("a usable spot");
            assert!((k - kelvin).abs() / kelvin < 0.02, "{kelvin} K read as {k}");
            assert!(tint.abs() < 2.0, "tint {tint}");
        }
    }

    #[test]
    fn dark_or_clipped_spots_are_refused() {
        let m = xyz_to_cam();
        assert_eq!(neutral_temp_tint(&m, [0.0, 0.2, 0.2]), None);
        assert_eq!(neutral_temp_tint(&m, [1.0, 0.5, 0.5]), None);
    }

    #[test]
    fn sample_block_averages_and_stays_inside() {
        let size = (4, 3);
        let rgb: Vec<[f32; 3]> = (0..12).map(|i| [i as f32, 0.0, 1.0]).collect();
        assert_eq!(sample_rect(size, [0.0, 0.0], 1), (0, 0, 3, 3));
        assert_eq!(sample_rect(size, [1.0, 1.0], 1), (1, 0, 3, 3));
        assert_eq!(sample_rect(size, [0.5, 0.5], 0), (2, 1, 1, 1));
        assert_eq!(sample_block(&rgb, size, [0.5, 0.5], 0), [6.0, 0.0, 1.0]);
        // Rows 0..3, columns 0..3: mean of 0,1,2,4,5,6,8,9,10.
        assert_eq!(sample_block(&rgb, size, [0.0, 0.0], 1), [5.0, 0.0, 1.0]);
    }

    #[test]
    fn picture_points_follow_crop_and_orientation() {
        let full = Crop::default();
        let src = picture_to_source(Orientation::Normal, (60, 40), &full, (0.25, 0.75)).unwrap();
        assert!((src[0] - 0.25).abs() < 1e-6 && (src[1] - 0.75).abs() < 1e-6);
        // Rotated 90 degrees: the displayed top-left is the sensor's bottom-left.
        let src = picture_to_source(Orientation::Rotate90, (40, 60), &full, (0.0, 0.0)).unwrap();
        assert!((src[0] - 0.0).abs() < 1e-6 && (src[1] - 1.0).abs() < 1e-6);
        let half = Crop {
            left: 0.5,
            ..Crop::default()
        };
        let src = picture_to_source(Orientation::Normal, (60, 40), &half, (0.0, 0.5)).unwrap();
        assert!((src[0] - 0.5).abs() < 1e-6);
        let tilted = Crop {
            angle: 30.0,
            ..Crop::default()
        };
        assert_eq!(
            picture_to_source(Orientation::Normal, (60, 40), &tilted, (0.0, 0.0)),
            None
        );
    }
}
