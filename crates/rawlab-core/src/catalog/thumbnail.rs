//! Catalog thumbnails: small upright JPEGs, made from the camera's embedded preview at import
//! and from the developed image after an edit.

use crate::decode::{Orientation, PreviewImage};
use crate::export::{PixelLayout, encode_jpeg};

use super::CatalogError;

/// Longest side of a stored thumbnail, in pixels: sharp in a 160-point grid cell on a Retina
/// screen.
pub const THUMBNAIL_SIDE: u32 = 320;

/// JPEG quality of stored thumbnails; small files, no visible blocking at grid size.
const QUALITY: u8 = 85;

/// A decoded thumbnail, ready to upload for display: tightly packed RGBA8 sRGB.
#[derive(Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Thumbnail({}x{})", self.width, self.height)
    }
}

/// Size that fits `size` inside a `max_side` square, keeping the aspect ratio and never
/// enlarging. Both sides are at least 1.
pub fn thumbnail_size(size: (u32, u32), max_side: u32) -> (u32, u32) {
    let (w, h) = (size.0.max(1), size.1.max(1));
    let long = w.max(h);
    if long <= max_side {
        return (w, h);
    }
    let scale = max_side as f64 / long as f64;
    let side = |v: u32| ((v as f64 * scale).round() as u32).clamp(1, max_side);
    (side(w), side(h))
}

/// An upright thumbnail from an embedded preview: turned by the RAW's `orientation` and scaled
/// to fit `max_side`. Takes the preview by value so its pixels are not copied.
pub fn preview_thumbnail(preview: PreviewImage, orientation: Orientation, max_side: u32) -> PreviewImage {
    let size = (preview.width, preview.height);
    let Some(buf) = image::RgbImage::from_raw(size.0, size.1, preview.rgb) else {
        // A preview whose pixel count does not match its size has nothing usable.
        return PreviewImage {
            width: 0,
            height: 0,
            rgb: Vec::new(),
        };
    };
    let (w, h) = thumbnail_size(size, max_side);
    let mut img = image::DynamicImage::ImageRgb8(buf).thumbnail(w, h);
    img.apply_orientation(image_orientation(orientation));
    let rgb = img.to_rgb8();
    PreviewImage {
        width: rgb.width(),
        height: rgb.height(),
        rgb: rgb.into_raw(),
    }
}

fn image_orientation(o: Orientation) -> image::metadata::Orientation {
    use image::metadata::Orientation as I;
    match o {
        Orientation::Normal => I::NoTransforms,
        Orientation::FlipHorizontal => I::FlipHorizontal,
        Orientation::Rotate180 => I::Rotate180,
        Orientation::FlipVertical => I::FlipVertical,
        Orientation::Transpose => I::Rotate90FlipH,
        Orientation::Rotate90 => I::Rotate90,
        Orientation::Transverse => I::Rotate270FlipH,
        Orientation::Rotate270 => I::Rotate270,
    }
}

/// Encode thumbnail pixels for storage.
pub fn encode_thumbnail(
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
) -> Result<Vec<u8>, CatalogError> {
    encode_jpeg(width, height, pixels, layout, QUALITY, 72)
        .map_err(|e| CatalogError::Thumbnail(e.to_string()))
}

/// Decode a stored thumbnail for display.
pub fn decode_thumbnail(jpeg: &[u8]) -> Result<Thumbnail, CatalogError> {
    let img = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)
        .map_err(|e| CatalogError::Thumbnail(e.to_string()))?
        .to_rgba8();
    Ok(Thumbnail {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}
