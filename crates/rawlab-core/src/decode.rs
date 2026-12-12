//! RAW decoding behind the [`RawDecoder`] trait.
//!
//! Step 1 ships the pure-Rust `rawler` backend, which needs no system libraries on macOS.
//! A LibRaw backend can be added later without changing callers.

use std::path::Path;

use crate::color::Mat3;

/// Errors raised while turning a RAW file into a [`RawFrame`].
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("could not read the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("this camera or file format is not supported yet: {0}")]
    Unsupported(String),
    #[error("the RAW file could not be decoded: {0}")]
    Corrupt(String),
}

/// How the decoded sensor image must be turned to look upright, as stored in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Orientation {
    #[default]
    Normal,
    FlipHorizontal,
    Rotate180,
    FlipVertical,
    Transpose,
    /// Rotate 90 degrees clockwise to display (EXIF 6).
    Rotate90,
    Transverse,
    /// Rotate 270 degrees clockwise to display (EXIF 8).
    Rotate270,
}

impl Orientation {
    /// True when the displayed image has width and height swapped.
    pub fn swaps_axes(self) -> bool {
        matches!(
            self,
            Self::Transpose | Self::Rotate90 | Self::Transverse | Self::Rotate270
        )
    }

    /// Affine map from a displayed coordinate (u, v) in 0..1 to the source coordinate.
    /// Returned as two rows: `src_u = r0 . (u, v, 1)`, `src_v = r1 . (u, v, 1)`.
    pub fn display_to_source(self) -> [[f32; 3]; 2] {
        match self {
            Self::Normal => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            Self::FlipHorizontal => [[-1.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
            Self::Rotate180 => [[-1.0, 0.0, 1.0], [0.0, -1.0, 1.0]],
            Self::FlipVertical => [[1.0, 0.0, 0.0], [0.0, -1.0, 1.0]],
            Self::Transpose => [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
            Self::Rotate90 => [[0.0, 1.0, 0.0], [-1.0, 0.0, 1.0]],
            Self::Transverse => [[0.0, -1.0, 1.0], [-1.0, 0.0, 1.0]],
            Self::Rotate270 => [[0.0, -1.0, 1.0], [1.0, 0.0, 0.0]],
        }
    }
}

/// A decoded Bayer RAW image plus the metadata the develop pipeline needs.
///
/// `data` holds the cropped sensor values, one `u16` per photosite, row-major.
#[derive(Clone)]
pub struct RawFrame {
    pub make: String,
    pub model: String,
    pub width: u32,
    pub height: u32,
    /// Color of each photosite in the repeating 2x2 tile, in order (0,0), (1,0), (0,1), (1,1)
    /// as (x, y). 0 = red, 1 = green, 2 = blue.
    pub cfa: [u8; 4],
    /// Black level for each position of the 2x2 tile, same order as `cfa`.
    pub black: [f32; 4],
    /// Sensor saturation value.
    pub white: f32,
    /// As-shot white balance multipliers (red, green, blue), green = 1.
    pub as_shot_wb: [f32; 3],
    /// Matrix from CIE XYZ (D65) to camera RGB, as stored for this camera model.
    pub xyz_to_cam: Mat3,
    pub orientation: Orientation,
    pub data: Vec<u16>,
}

impl std::fmt::Debug for RawFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawFrame")
            .field("camera", &self.camera_name())
            .field("size", &(self.width, self.height))
            .field("cfa", &self.cfa)
            .field("black", &self.black)
            .field("white", &self.white)
            .field("as_shot_wb", &self.as_shot_wb)
            .field("orientation", &self.orientation)
            .finish_non_exhaustive()
    }
}

impl RawFrame {
    pub fn camera_name(&self) -> String {
        format!("{} {}", self.make, self.model).trim().to_string()
    }

    /// Size of the upright image, after orientation is applied.
    pub fn display_size(&self) -> (u32, u32) {
        if self.orientation.swaps_axes() {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// CFA color at sensor position (x, y) of the cropped image.
    pub fn color_at(&self, x: u32, y: u32) -> u8 {
        self.cfa[((y & 1) * 2 + (x & 1)) as usize]
    }

    /// Black level at sensor position (x, y).
    pub fn black_at(&self, x: u32, y: u32) -> f32 {
        self.black[((y & 1) * 2 + (x & 1)) as usize]
    }
}

/// Anything that can turn a RAW file into a [`RawFrame`].
pub trait RawDecoder: Send + Sync {
    fn name(&self) -> &'static str;
    fn decode_file(&self, path: &Path) -> Result<RawFrame, DecodeError>;
}

/// The default decoder for this build.
pub fn default_decoder() -> Box<dyn RawDecoder> {
    Box::new(RawlerDecoder)
}

/// Decode a file with the default decoder.
pub fn decode_file(path: impl AsRef<Path>) -> Result<RawFrame, DecodeError> {
    default_decoder().decode_file(path.as_ref())
}

/// Pure-Rust decoder backed by the `rawler` crate.
pub struct RawlerDecoder;

impl RawDecoder for RawlerDecoder {
    fn name(&self) -> &'static str {
        "rawler"
    }

    fn decode_file(&self, path: &Path) -> Result<RawFrame, DecodeError> {
        if !path.exists() {
            return Err(DecodeError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                path.display().to_string(),
            )));
        }
        let img = rawler::decode_file(path).map_err(|e| match e {
            rawler::RawlerError::Unsupported { .. } => DecodeError::Unsupported(e.to_string()),
            other => DecodeError::Corrupt(other.to_string()),
        })?;
        frame_from_rawler(img)
    }
}

fn frame_from_rawler(img: rawler::RawImage) -> Result<RawFrame, DecodeError> {
    use rawler::rawimage::{RawImageData, RawPhotometricInterpretation};

    let cfa = match &img.photometric {
        RawPhotometricInterpretation::Cfa(cfg) => cfg.cfa.clone(),
        _ => {
            return Err(DecodeError::Unsupported(
                "only Bayer-sensor RAW files are supported in this version".into(),
            ));
        }
    };
    if img.cpp != 1 || cfa.width != 2 || cfa.height != 2 {
        return Err(DecodeError::Unsupported(format!(
            "sensor pattern {} ({}x{}) is not a 2x2 Bayer pattern; X-Trans and similar sensors \
             arrive with the LibRaw backend",
            cfa.name, cfa.width, cfa.height
        )));
    }

    // Use the recommended crop, else the active area, else the whole sensor.
    let (x0, y0, w, h) = match img.crop_area.or(img.active_area) {
        Some(r) => (r.p.x, r.p.y, r.d.w, r.d.h),
        None => (0, 0, img.width, img.height),
    };
    if w < 2 || h < 2 || x0 + w > img.width || y0 + h > img.height {
        return Err(DecodeError::Corrupt("invalid crop area".into()));
    }

    let mut cfa_tile = [0u8; 4];
    for (i, (dx, dy)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
        let c = cfa.color_at(y0 + dy, x0 + dx);
        if c > 2 {
            return Err(DecodeError::Unsupported(format!(
                "CFA color {c} is not red, green or blue"
            )));
        }
        cfa_tile[i] = c as u8;
    }

    // Black levels follow the pattern position; shift them by the crop origin.
    let bl = img.blacklevel.shift(x0, y0).as_bayer_array();
    let black_raw = if img.blacklevel.levels.len() == 1 {
        [bl[0]; 4]
    } else {
        bl
    };
    let white_raw = img
        .whitelevel
        .as_bayer_array()
        .iter()
        .cloned()
        .fold(0.0f32, f32::max);

    // Copy the cropped area into a tight u16 buffer. Float sources are rescaled to u16.
    let src_w = img.width;
    let (data, black, white) = match &img.data {
        RawImageData::Integer(v) => {
            let mut out = Vec::with_capacity(w * h);
            for row in y0..y0 + h {
                out.extend_from_slice(&v[row * src_w + x0..row * src_w + x0 + w]);
            }
            (out, black_raw, white_raw)
        }
        RawImageData::Float(v) => {
            let scale = if white_raw > 0.0 {
                65535.0 / white_raw
            } else {
                65535.0
            };
            let mut out = Vec::with_capacity(w * h);
            for row in y0..y0 + h {
                out.extend(
                    v[row * src_w + x0..row * src_w + x0 + w]
                        .iter()
                        .map(|&f| (f * scale).clamp(0.0, 65535.0) as u16),
                );
            }
            (out, black_raw.map(|b| b * scale), 65535.0)
        }
    };

    let xyz_to_cam = pick_color_matrix(&img);
    let as_shot_wb = {
        let c = img.wb_coeffs;
        if c[0].is_finite() && c[1].is_finite() && c[2].is_finite() && c[0] > 0.0 && c[1] > 0.0 && c[2] > 0.0
        {
            [c[0] / c[1], 1.0, c[2] / c[1]]
        } else {
            // No usable as-shot white balance: assume daylight.
            crate::color::multipliers_for_white(&xyz_to_cam, crate::color::cct_to_xyz(5500.0))
        }
    };

    Ok(RawFrame {
        make: img.clean_make.clone(),
        model: img.clean_model.clone(),
        width: w as u32,
        height: h as u32,
        cfa: cfa_tile,
        black,
        white,
        as_shot_wb,
        xyz_to_cam,
        orientation: map_orientation(img.orientation),
        data,
    })
}

fn pick_color_matrix(img: &rawler::RawImage) -> Mat3 {
    use rawler::imgop::xyz::Illuminant;
    let flat = img
        .color_matrix
        .get(&Illuminant::D65)
        .or_else(|| img.color_matrix.values().next())
        .filter(|m| m.len() >= 9);
    if let Some(m) = flat {
        return [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]];
    }
    let m = img.xyz_to_cam;
    let mat = [m[0], m[1], m[2]];
    if mat.iter().flatten().any(|v| *v != 0.0) {
        mat
    } else {
        // Unknown camera matrix: treat the camera as sRGB so the image is at least viewable.
        crate::color::invert3(&crate::color::SRGB_TO_XYZ).unwrap_or(crate::color::IDENTITY)
    }
}

fn map_orientation(o: rawler::decoders::Orientation) -> Orientation {
    use rawler::decoders::Orientation as R;
    match o {
        R::HorizontalFlip => Orientation::FlipHorizontal,
        R::Rotate180 => Orientation::Rotate180,
        R::VerticalFlip => Orientation::FlipVertical,
        R::Transpose => Orientation::Transpose,
        R::Rotate90 => Orientation::Rotate90,
        R::Transverse => Orientation::Transverse,
        R::Rotate270 => Orientation::Rotate270,
        R::Normal | R::Unknown => Orientation::Normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orientation_maps_corners() {
        // Displayed top-left (0,0) of a Rotate90 image comes from the source's bottom-left (0,1).
        let m = Orientation::Rotate90.display_to_source();
        let apply = |u: f32, v: f32| {
            (
                m[0][0] * u + m[0][1] * v + m[0][2],
                m[1][0] * u + m[1][1] * v + m[1][2],
            )
        };
        assert_eq!(apply(0.0, 0.0), (0.0, 1.0));
        assert_eq!(apply(1.0, 0.0), (0.0, 0.0));
        let n = Orientation::Normal.display_to_source();
        assert_eq!(n, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    }

    #[test]
    fn missing_file_is_io_error() {
        let err = decode_file("/definitely/not/here.ARW").unwrap_err();
        assert!(matches!(err, DecodeError::Io(_)));
    }

    /// Runs on a real Sony file when one is present in `test-images/`.
    #[test]
    #[ignore = "needs a RAW file in test-images/"]
    fn decodes_sony_sample() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images");
        let file = std::fs::read_dir(&dir)
            .expect("test-images/ exists")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("arw")))
            .expect("an .ARW file in test-images/");
        let frame = decode_file(&file).expect("decodes");
        assert!(frame.width > 1000 && frame.height > 1000);
        assert!(frame.white > frame.black[0]);
        println!("{frame:?}");
    }
}
