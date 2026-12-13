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
    /// Drop the sensor samples and keep only the metadata. Once a photo is on the GPU, the UI
    /// needs just the metadata to resolve develop parameters, and the samples (about 48 MB for
    /// 24 MP) would count against the idle memory budget. The result has empty `data`, so it
    /// cannot be rendered on the CPU or uploaded again.
    pub fn into_metadata(mut self) -> RawFrame {
        self.data = Vec::new();
        self
    }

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

/// File extensions (lowercase) of every RAW format we know of, decodable or not. The export
/// guard refuses to write over any of them. What can be opened is [`RawDecoder::extensions`].
pub const RAW_EXTENSIONS: &[&str] = &[
    "arw", "srf", "sr2", "cr2", "cr3", "crw", "nef", "nrw", "raf", "rw2", "orf", "pef", "dng", "rwl", "iiq",
    "3fr", "fff", "mos", "srw", "x3f", "erf", "kdc", "dcr", "mrw",
];

/// True if the path looks like a RAW original (any letter case). Exports must never write over one.
pub fn is_raw_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RAW_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Anything that can turn a RAW file into a [`RawFrame`].
pub trait RawDecoder: Send + Sync {
    fn name(&self) -> &'static str;
    /// File extensions (lowercase) this backend can open, for the Open dialog. Always a subset
    /// of [`RAW_EXTENSIONS`].
    fn extensions(&self) -> &'static [&'static str];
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

    fn extensions(&self) -> &'static [&'static str] {
        &[
            "arw", "sr2", "srf", "cr2", "cr3", "nef", "raf", "rw2", "orf", "pef", "dng",
        ]
    }

    fn decode_file(&self, path: &Path) -> Result<RawFrame, DecodeError> {
        if !path.exists() {
            return Err(DecodeError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                path.display().to_string(),
            )));
        }
        // A malformed file must give an error, never take the app down: rawler can panic on
        // some corrupt inputs, so contain that here.
        let decoded = std::panic::catch_unwind(|| rawler::decode_file(path))
            .map_err(|_| DecodeError::Corrupt("the decoder failed on this file".into()))?;
        let img = decoded.map_err(|e| match e {
            rawler::RawlerError::Unsupported { .. } => DecodeError::Unsupported(e.to_string()),
            other => DecodeError::Corrupt(other.to_string()),
        })?;
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| frame_from_rawler(img)))
            .map_err(|_| DecodeError::Corrupt("the decoder failed on this file".into()))?
    }
}

/// Sensor samples as a decoder hands them over.
pub(crate) enum Samples<'a> {
    Integer(&'a [u16]),
    Float(&'a [f32]),
}

/// Everything a backend reports about a Bayer sensor image, in backend-neutral form.
/// [`build_frame`] turns it into a [`RawFrame`]; keeping that step separate lets it be tested
/// without RAW files.
pub(crate) struct SensorImage<'a> {
    pub make: String,
    pub model: String,
    /// Full sensor size, including masked borders.
    pub width: usize,
    pub height: usize,
    /// CFA colors at sensor positions (0,0), (1,0), (0,1), (1,1) as (x, y).
    pub cfa: [u8; 4],
    /// Black levels at the same four sensor positions.
    pub black: [f32; 4],
    pub white: f32,
    /// As-shot multipliers (R, G, B, E); non-finite or non-positive means "not recorded".
    pub wb_coeffs: [f32; 4],
    pub xyz_to_cam: Mat3,
    pub orientation: Orientation,
    /// Area to keep, as (x, y, width, height). `None` keeps the whole sensor.
    pub crop: Option<(usize, usize, usize, usize)>,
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
    let needed = s.width * s.height;
    let have = match s.samples {
        Samples::Integer(v) => v.len(),
        Samples::Float(v) => v.len(),
    };
    if have < needed {
        return Err(DecodeError::Corrupt(format!(
            "image data is truncated ({have} of {needed} samples)"
        )));
    }
    if s.cfa.iter().any(|&c| c > 2) {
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
    let cfa = shifted(s.cfa);
    let black_idx = shifted([0, 1, 2, 3]);
    let black_raw = black_idx.map(|i| s.black[i as usize]);

    let (data, black, white) = match s.samples {
        Samples::Integer(v) => {
            let mut out = Vec::with_capacity(w * h);
            for row in y0..y0 + h {
                out.extend_from_slice(&v[row * s.width + x0..row * s.width + x0 + w]);
            }
            (out, black_raw, s.white)
        }
        Samples::Float(v) => {
            let scale = 65535.0 / s.white;
            let mut out = Vec::with_capacity(w * h);
            for row in y0..y0 + h {
                out.extend(
                    v[row * s.width + x0..row * s.width + x0 + w]
                        .iter()
                        .map(|&f| (f * scale).clamp(0.0, 65535.0) as u16),
                );
            }
            (out, black_raw.map(|b| b * scale), 65535.0)
        }
    };

    let c = s.wb_coeffs;
    let as_shot_wb = if [c[0], c[1], c[2]].iter().all(|v| v.is_finite() && *v > 0.0) {
        [c[0] / c[1], 1.0, c[2] / c[1]]
    } else {
        // No usable as-shot white balance: assume daylight.
        crate::color::multipliers_for_white(&s.xyz_to_cam, crate::color::cct_to_xyz(5500.0))
    };

    Ok(RawFrame {
        make: s.make,
        model: s.model,
        width: w as u32,
        height: h as u32,
        cfa,
        black,
        white,
        as_shot_wb,
        xyz_to_cam: s.xyz_to_cam,
        orientation: s.orientation,
        data,
    })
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
    let tile = |f: &dyn Fn(usize, usize) -> usize| [f(0, 0), f(1, 0), f(0, 1), f(1, 1)];
    let cfa_colors = tile(&|x, y| cfa.color_at(y, x)).map(|c| c.min(255) as u8);
    let bl = img.blacklevel.as_bayer_array();
    let black = if img.blacklevel.levels.len() == 1 {
        [bl[0]; 4]
    } else {
        bl
    };
    let white = img
        .whitelevel
        .as_bayer_array()
        .iter()
        .cloned()
        .fold(0.0f32, f32::max);
    let crop = img
        .crop_area
        .or(img.active_area)
        .map(|r| (r.p.x, r.p.y, r.d.w, r.d.h));
    let samples = match &img.data {
        RawImageData::Integer(v) => Samples::Integer(v),
        RawImageData::Float(v) => Samples::Float(v),
    };
    build_frame(SensorImage {
        make: img.clean_make.clone(),
        model: img.clean_model.clone(),
        width: img.width,
        height: img.height,
        cfa: cfa_colors,
        black,
        white,
        wb_coeffs: img.wb_coeffs,
        xyz_to_cam: pick_color_matrix(&img),
        orientation: map_orientation(img.orientation),
        crop,
        samples,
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
    fn openable_formats_are_all_guarded_raw_formats() {
        let exts = default_decoder().extensions();
        assert!(exts.contains(&"arw"), "Sony first");
        for e in exts {
            assert!(
                RAW_EXTENSIONS.contains(e),
                "{e} can be opened but is not export-guarded"
            );
        }
    }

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

    #[test]
    fn garbage_file_is_an_error_not_a_panic() {
        let dir = std::env::temp_dir().join(format!("rawlab-garbage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in [
            ("empty.ARW", Vec::new()),
            ("text.ARW", b"not a raw file at all".to_vec()),
            // A TIFF header followed by nonsense, which gets past format detection.
            (
                "tiff.ARW",
                [b"II*\0\x08\0\0\0".to_vec(), vec![0xAB; 4096]].concat(),
            ),
        ] {
            let path = dir.join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(decode_file(&path).is_err(), "{name} should fail to decode");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn sensor(data: &[u16]) -> SensorImage<'_> {
        SensorImage {
            make: "Sony".into(),
            model: "ILCE-7M2".into(),
            width: 6,
            height: 4,
            cfa: [0, 1, 1, 2], // RGGB at the sensor origin
            black: [100.0, 200.0, 300.0, 400.0],
            white: 4095.0,
            wb_coeffs: [2.0, 1.0, 1.5, f32::NAN],
            xyz_to_cam: crate::color::invert3(&crate::color::REC2020_TO_XYZ).unwrap(),
            orientation: Orientation::Rotate90,
            crop: None,
            samples: Samples::Integer(data),
        }
    }

    fn ramp() -> Vec<u16> {
        (0..24).map(|i| 1000 + i as u16).collect()
    }

    #[test]
    fn builds_frame_without_crop() {
        let data = ramp();
        let f = build_frame(sensor(&data)).unwrap();
        assert_eq!((f.width, f.height), (6, 4));
        assert_eq!(f.cfa, [0, 1, 1, 2]);
        assert_eq!(f.black, [100.0, 200.0, 300.0, 400.0]);
        assert_eq!(f.as_shot_wb, [2.0, 1.0, 1.5]);
        assert_eq!(f.orientation, Orientation::Rotate90);
        assert_eq!(f.data, data);
    }

    #[test]
    fn odd_crop_shifts_cfa_and_black_levels() {
        let data = ramp();
        let mut s = sensor(&data);
        s.crop = Some((1, 1, 4, 2)); // starts on a blue photosite
        let f = build_frame(s).unwrap();
        assert_eq!((f.width, f.height), (4, 2));
        assert_eq!(f.cfa, [2, 1, 1, 0]); // BGGR
        assert_eq!(f.black, [400.0, 300.0, 200.0, 100.0]);
        assert_eq!(&f.data[..4], &[1007, 1008, 1009, 1010]); // row 1, columns 1..5
        assert_eq!(f.data[4], 1013); // row 2, column 1
    }

    #[test]
    fn float_samples_are_rescaled_to_u16() {
        let data: Vec<f32> = (0..24).map(|i| i as f32 / 23.0).collect();
        let mut s = sensor(&[]);
        s.samples = Samples::Float(&data);
        s.white = 1.0;
        s.black = [0.1; 4];
        let f = build_frame(s).unwrap();
        assert_eq!(f.white, 65535.0);
        assert!((f.black[0] - 6553.5).abs() < 0.1);
        assert_eq!(f.data[0], 0);
        assert_eq!(f.data[23], 65535);
    }

    #[test]
    fn missing_white_balance_falls_back_to_daylight() {
        let data = ramp();
        let mut s = sensor(&data);
        s.wb_coeffs = [f32::NAN; 4];
        let f = build_frame(s).unwrap();
        assert_eq!(f.as_shot_wb[1], 1.0);
        assert!(f.as_shot_wb.iter().all(|m| m.is_finite() && *m > 0.0));
        let mut s = sensor(&data);
        s.wb_coeffs = [0.0, 1.0, 1.0, 0.0];
        assert_ne!(build_frame(s).unwrap().as_shot_wb[0], 0.0);
    }

    #[test]
    fn truncated_data_is_an_error_not_a_panic() {
        let data = vec![1000u16; 10];
        assert!(matches!(build_frame(sensor(&data)), Err(DecodeError::Corrupt(_))));
    }

    #[test]
    fn bad_crop_is_an_error() {
        let data = ramp();
        let mut s = sensor(&data);
        s.crop = Some((4, 0, 4, 4));
        assert!(matches!(build_frame(s), Err(DecodeError::Corrupt(_))));
    }

    #[test]
    fn non_rgb_cfa_is_unsupported() {
        let data = ramp();
        let mut s = sensor(&data);
        s.cfa = [0, 1, 3, 2];
        assert!(matches!(build_frame(s), Err(DecodeError::Unsupported(_))));
    }

    #[test]
    fn white_must_exceed_black() {
        let data = ramp();
        let mut s = sensor(&data);
        s.white = 300.0;
        assert!(matches!(build_frame(s), Err(DecodeError::Corrupt(_))));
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

    #[test]
    fn metadata_frame_drops_samples_but_resolves_the_same() {
        let frame = crate::synthetic::gradient_frame(16, 8);
        let recipe = crate::EditRecipe {
            exposure: 0.5,
            ..Default::default()
        };
        let before = crate::DevelopParams::resolve(&frame, &recipe);
        let meta = frame.clone().into_metadata();
        assert!(meta.data.is_empty());
        assert_eq!(meta.data.capacity(), 0);
        assert_eq!((meta.width, meta.height), (frame.width, frame.height));
        assert_eq!(before, crate::DevelopParams::resolve(&meta, &recipe));
    }
}
