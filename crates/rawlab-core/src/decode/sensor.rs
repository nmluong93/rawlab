//! The backend-neutral step from what a decoder reports to a [`RawFrame`]: crop, CFA and black
//! level alignment, X-Trans interpolation, white balance fallback, and the lens analysis every
//! photo gets.

use crate::color::Mat3;
use crate::lens::{PhotoLens, estimate_lateral_ca};

use super::xtrans::{self, XTransCfa};
use super::{DecodeError, Orientation, RawFrame, SensorLayout};

/// Sensor samples as a decoder hands them over.
pub(crate) enum Samples<'a> {
    Integer(&'a [u16]),
    Float(&'a [f32]),
}

/// How a decoder's samples are arranged on the sensor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mosaic {
    /// A 2x2 Bayer filter: colors at sensor positions (0,0), (1,0), (0,1), (1,1) as (x, y).
    Bayer([u8; 4]),
    /// Fujifilm's 6x6 X-Trans filter, from the sensor origin. Interpolated to RGB here.
    XTrans(XTransCfa),
    /// Three samples per pixel (a linear DNG).
    Rgb,
}

impl Mosaic {
    fn samples(&self) -> usize {
        match self {
            Self::Bayer(_) | Self::XTrans(_) => 1,
            Self::Rgb => 3,
        }
    }

    fn colors_are_rgb(&self) -> bool {
        match self {
            Self::Bayer(cfa) => cfa.iter().all(|&c| c <= 2),
            Self::XTrans(cfa) => cfa.iter().flatten().all(|&c| c <= 2),
            Self::Rgb => true,
        }
    }
}

/// Everything a backend reports about a sensor image, in backend-neutral form.
/// [`build_frame`] turns it into a [`RawFrame`]; keeping that step separate lets it be tested
/// without RAW files.
pub(crate) struct SensorImage<'a> {
    pub make: String,
    pub model: String,
    /// Full sensor size, including masked borders.
    pub width: usize,
    pub height: usize,
    /// The color filter, or three samples per pixel (`samples` then holds width * height * 3
    /// values).
    pub mosaic: Mosaic,
    /// Black levels at the four Bayer positions of [`Mosaic::Bayer`]; for RGB, red, green, blue
    /// and unused; for X-Trans, the first stands for every site.
    pub black: [f32; 4],
    pub white: f32,
    /// As-shot multipliers (R, G, B, E); non-finite or non-positive means "not recorded".
    pub wb_coeffs: [f32; 4],
    pub xyz_to_cam: Mat3,
    pub orientation: Orientation,
    /// Area to keep, as (x, y, width, height). `None` keeps the whole sensor.
    pub crop: Option<(usize, usize, usize, usize)>,
    /// What the backend read about the lens; lensfun matching and CA measurement happen here.
    pub lens: PhotoLens,
    pub samples: Samples<'a>,
}

pub(crate) fn build_frame(s: SensorImage<'_>) -> Result<RawFrame, DecodeError> {
    let (x0, y0, w, h) = s.crop.unwrap_or((0, 0, s.width, s.height));
    if w < 2 || h < 2 || x0 + w > s.width || y0 + h > s.height {
        return Err(DecodeError::Corrupt(format!(
            "invalid crop {w}x{h} at ({x0},{y0}) for a {}x{} sensor",
            s.width, s.height
        )));
    }
    let spp = s.mosaic.samples();
    let needed = s.width * s.height * spp;
    let have = match s.samples {
        Samples::Integer(v) => v.len(),
        Samples::Float(v) => v.len(),
    };
    if have < needed {
        return Err(DecodeError::Corrupt(format!(
            "image data is truncated ({have} of {needed} samples)"
        )));
    }
    if !s.mosaic.colors_are_rgb() {
        return Err(DecodeError::Unsupported(
            "CFA colors other than red, green and blue".into(),
        ));
    }
    if s.white <= s.black.iter().cloned().fold(0.0, f32::max) {
        return Err(DecodeError::Corrupt(
            "white level is not above the black level".into(),
        ));
    }

    // The crop origin's parity decides which tile position becomes the new (0,0).
    let shifted = |a: [u8; 4]| -> [u8; 4] {
        let at = |dx: usize, dy: usize| a[((y0 + dy) % 2) * 2 + (x0 + dx) % 2];
        [at(0, 0), at(1, 0), at(0, 1), at(1, 1)]
    };
    // RGB has no mosaic: its black levels are per channel, and the CFA is never read. X-Trans
    // becomes RGB below, so its pattern only needs the crop's phase.
    let (cfa, black_raw) = match &s.mosaic {
        Mosaic::Bayer(c) => (shifted(*c), shifted([0, 1, 2, 3]).map(|i| s.black[i as usize])),
        Mosaic::XTrans(_) | Mosaic::Rgb => ([0, 1, 1, 2], s.black),
    };
    // The samples of row `row` inside the crop.
    let row_range = |row: usize| (row * s.width + x0) * spp..(row * s.width + x0 + w) * spp;

    let (data, black, white) = match s.samples {
        Samples::Integer(v) => {
            let mut out = Vec::with_capacity(w * h * spp);
            for row in y0..y0 + h {
                out.extend_from_slice(&v[row_range(row)]);
            }
            (out, black_raw, s.white)
        }
        Samples::Float(v) => {
            let scale = 65535.0 / s.white;
            let mut out = Vec::with_capacity(w * h * spp);
            for row in y0..y0 + h {
                out.extend(
                    v[row_range(row)]
                        .iter()
                        .map(|&f| (f * scale).clamp(0.0, 65535.0) as u16),
                );
            }
            (out, black_raw.map(|b| b * scale), 65535.0)
        }
    };
    let (layout, data, black, white) = match &s.mosaic {
        Mosaic::Bayer(_) => (SensorLayout::Bayer, data, black, white),
        Mosaic::Rgb => (SensorLayout::Rgb, data, black, white),
        Mosaic::XTrans(p) => {
            let phased: XTransCfa =
                std::array::from_fn(|y| std::array::from_fn(|x| p[(y0 + y) % 6][(x0 + x) % 6]));
            let rgb = xtrans::interpolate(&data, w, h, &phased, black[0], white);
            (SensorLayout::Rgb, rgb, [0.0; 4], 65535.0)
        }
    };

    let c = s.wb_coeffs;
    let as_shot_wb = if [c[0], c[1], c[2]].iter().all(|v| v.is_finite() && *v > 0.0) {
        [c[0] / c[1], 1.0, c[2] / c[1]]
    } else {
        // No usable as-shot white balance: assume daylight.
        crate::color::multipliers_for_white(&s.xyz_to_cam, crate::color::cct_to_xyz(5500.0))
    };

    let mut frame = RawFrame {
        make: s.make,
        model: s.model,
        width: w as u32,
        height: h as u32,
        layout,
        cfa,
        black,
        white,
        as_shot_wb,
        xyz_to_cam: s.xyz_to_cam,
        orientation: s.orientation,
        lens: s.lens,
        camera_profiles: Vec::new(),
        data,
    };
    frame.lens.match_lensfun(&frame.make, &frame.model);
    // Measured for every photo (tens of milliseconds), so Remove Chromatic Aberration works
    // whichever profile the user picks later.
    frame.lens.auto_ca = estimate_lateral_ca(&frame);
    Ok(frame)
}
