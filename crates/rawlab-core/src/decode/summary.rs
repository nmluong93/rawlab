//! [`PhotoSummary`]: what the library needs from a RAW file (camera, lens, capture time and the
//! JPEG preview the camera embedded) without decoding the sensor data.

use super::Orientation;

/// 8-bit sRGB pixels, tightly packed RGB rows.
#[derive(Clone, PartialEq, Eq)]
pub struct PreviewImage {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl std::fmt::Debug for PreviewImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PreviewImage({}x{})", self.width, self.height)
    }
}

/// Facts about a photo read cheaply at import time.
#[derive(Debug, Clone, Default)]
pub struct PhotoSummary {
    pub make: String,
    pub model: String,
    pub lens: Option<String>,
    /// Capture time as the camera wrote it (EXIF `YYYY:MM:DD HH:MM:SS`), if any.
    pub captured: Option<String>,
    pub orientation: Orientation,
    /// The JPEG preview embedded by the camera, decoded, shrunk to at most 1024 pixels on its
    /// long side, and not yet turned upright: apply `orientation` to display it. `None` when the
    /// file has no usable preview.
    pub preview: Option<PreviewImage>,
}

impl PhotoSummary {
    pub fn camera_name(&self) -> String {
        format!("{} {}", self.make, self.model).trim().to_string()
    }
}
