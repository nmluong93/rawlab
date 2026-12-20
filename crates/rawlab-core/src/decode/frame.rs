//! [`RawFrame`], the decoded sensor image and its metadata, and [`Orientation`].

use crate::color::Mat3;
use crate::lens::PhotoLens;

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
    /// The EXIF Orientation value (1 to 8).
    pub fn exif_value(self) -> u16 {
        match self {
            Self::Normal => 1,
            Self::FlipHorizontal => 2,
            Self::Rotate180 => 3,
            Self::FlipVertical => 4,
            Self::Transpose => 5,
            Self::Rotate90 => 6,
            Self::Transverse => 7,
            Self::Rotate270 => 8,
        }
    }

    /// The orientation for an EXIF Orientation tag value (1..8); anything else is upright.
    pub fn from_exif(v: u16) -> Self {
        match v {
            2 => Self::FlipHorizontal,
            3 => Self::Rotate180,
            4 => Self::FlipVertical,
            5 => Self::Transpose,
            6 => Self::Rotate90,
            7 => Self::Transverse,
            8 => Self::Rotate270,
            _ => Self::Normal,
        }
    }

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

/// How the samples in [`RawFrame::data`] are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SensorLayout {
    /// One sample per photosite under a 2x2 Bayer color filter (`RawFrame::cfa`). The
    /// pipeline demosaics it.
    #[default]
    Bayer,
    /// Three samples per pixel, camera red, green and blue, already interpolated: a linear
    /// DNG, or a Fujifilm X-Trans mosaic interpolated at decode. `cfa` is
    /// unused and `black` holds the red, green and blue black levels.
    Rgb,
}

impl SensorLayout {
    /// Samples per pixel.
    pub const fn samples(self) -> usize {
        match self {
            Self::Bayer => 1,
            Self::Rgb => 3,
        }
    }
}

/// A decoded RAW image plus the metadata the develop pipeline needs.
///
/// `data` holds the cropped sensor values, row-major: one `u16` per photosite for a Bayer
/// sensor, three per pixel for [`SensorLayout::Rgb`].
#[derive(Clone)]
pub struct RawFrame {
    pub make: String,
    pub model: String,
    pub width: u32,
    pub height: u32,
    pub layout: SensorLayout,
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
    /// The lens: correction data in the file, EXIF lens facts, lensfun match, measured CA.
    pub lens: PhotoLens,
    /// The user's DCP profiles made for this camera (`camera_profile::profiles_for_camera`),
    /// attached after decoding. Empty when there are none.
    pub camera_profiles: Vec<std::sync::Arc<crate::camera_profile::Dcp>>,
    pub data: Vec<u16>,
}

impl std::fmt::Debug for RawFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawFrame")
            .field("camera", &self.camera_name())
            .field("size", &(self.width, self.height))
            .field("layout", &self.layout)
            .field("cfa", &self.cfa)
            .field("black", &self.black)
            .field("white", &self.white)
            .field("as_shot_wb", &self.as_shot_wb)
            .field("orientation", &self.orientation)
            .field("lens_model", &self.lens.lens_model)
            .field(
                "lens_profile",
                &self.lens.profile(None).map(|p| (p.source, p.name)),
            )
            .field("auto_ca", &self.lens.auto_ca)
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
