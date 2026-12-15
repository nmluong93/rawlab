//! Synthetic RAW frames for tests and benchmarks, so they run without sample files.

use crate::color;
use crate::decode::{Orientation, RawFrame};

const BLACK: f32 = 512.0;
const WHITE: f32 = 16383.0;
const RGGB: [u8; 4] = [0, 1, 1, 2];

fn frame(w: u32, h: u32, data: Vec<u16>) -> RawFrame {
    RawFrame {
        make: "Synthetic".into(),
        model: format!("{w}x{h}"),
        width: w,
        height: h,
        cfa: RGGB,
        black: [BLACK; 4],
        white: WHITE,
        as_shot_wb: [1.0, 1.0, 1.0],
        // Camera primaries equal to Rec.2020, so camera RGB is already the working space.
        xyz_to_cam: color::invert3(&color::REC2020_TO_XYZ).expect("invertible"),
        orientation: Orientation::Normal,
        lens: Default::default(),
        camera_profiles: Vec::new(),
        data,
    }
}

fn encode(v: f32) -> u16 {
    (BLACK + v.clamp(0.0, 1.0) * (WHITE - BLACK)).round() as u16
}

/// The bytes of a minimal DCP camera profile named `name` for `camera` (no tables), for tests
/// of reading, importing and picking profiles.
pub fn profile_dcp(name: &str, camera: &str) -> Vec<u8> {
    use crate::camera_profile::dcp::write::{Value, dcp};
    dcp(
        &[
            (50936, Value::Ascii(name.into())),
            (50708, Value::Ascii(camera.into())),
        ],
        false,
    )
}

/// A Bayer frame whose camera RGB at (x, y) is `f(x, y)` (0..1).
pub fn pattern_frame(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 3]) -> RawFrame {
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            data.push(encode(f(x, y)[RGGB[((y & 1) * 2 + (x & 1)) as usize] as usize]));
        }
    }
    frame(w, h, data)
}

/// A Bayer frame whose camera RGB is `rgb` (0..1) everywhere.
pub fn flat_frame(w: u32, h: u32, rgb: [f32; 3]) -> RawFrame {
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            data.push(encode(rgb[RGGB[((y & 1) * 2 + (x & 1)) as usize] as usize]));
        }
    }
    frame(w, h, data)
}

/// A Bayer frame with smooth color gradients: red rises left to right, blue top to bottom,
/// green in between. Deterministic, so CPU and GPU renders can be compared pixel by pixel.
pub fn gradient_frame(w: u32, h: u32) -> RawFrame {
    let mut data = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let u = x as f32 / (w - 1).max(1) as f32;
            let v = y as f32 / (h - 1).max(1) as f32;
            let rgb = [0.05 + 0.6 * u, 0.1 + 0.3 * (u + v), 0.05 + 0.6 * v];
            data.push(encode(rgb[RGGB[((y & 1) * 2 + (x & 1)) as usize] as usize]));
        }
    }
    frame(w, h, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_frame_has_expected_layout() {
        let f = flat_frame(4, 2, [0.0, 0.5, 1.0]);
        assert_eq!(f.data.len(), 8);
        assert_eq!(f.data[0], BLACK as u16); // (0,0) red = 0
        assert_eq!(f.data[1], encode(0.5)); // (1,0) green = 0.5
        assert_eq!(f.data[5], WHITE as u16); // (1,1) blue = 1
    }

    #[test]
    fn gradient_varies_across_the_frame() {
        let f = gradient_frame(16, 16);
        assert!(f.data[0] < f.data[14]); // red photosites brighten to the right
    }
}
