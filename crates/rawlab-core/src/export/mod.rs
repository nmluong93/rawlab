//! Writing developed images to disk: the export size, JPEG and TIFF encoding, and what is
//! embedded beside the pixels (an ICC color profile and the photo's metadata).
//!
//! - `settings`: [`FileSettings`]: format, bit depth, quality, sizing, color space.
//! - `size`: [`Resize`] and the export size.
//! - `jpeg`: quality levels, size limits and writing a JPEG.
//! - `sharpen`: output sharpening for screen, matte or glossy paper.
//! - `tiff`: writing a TIFF, 8 or 16 bits per channel.
//! - `dng`: writing a DNG of a sensor frame rawlab made (a merged HDR).
//! - `write`: writing a file through a temporary file, so a failure leaves no half file.
//! - `icc`: the ICC profile of the output color space.
//! - `exif`: the EXIF block (camera, lens, exposure, capture time, creator and copyright).

mod dng;
mod exif;
mod icc;
mod jpeg;
mod settings;
mod sharpen;
mod size;
mod tiff;
mod write;

pub use crate::decode::is_raw_path;
pub use crate::develop::OutputSpace;
pub use dng::write_dng;
pub use exif::{MetadataInclude, MetadataOptions, exif_block};
pub use icc::icc_profile;
pub use jpeg::{
    Embedded, PixelLayout, encode_jpeg, encode_with_settings, lightroom_quality_level,
    lightroom_quality_to_encoder, write_jpeg, write_jpeg_with_settings,
};
pub use settings::{BitDepth, FileFormat, FileSettings};
pub use sharpen::{OutputSharpening, SharpenAmount, SharpenFor};
pub use size::{MEGAPIXELS_RANGE, PERCENTAGE_RANGE, Resize, export_size, output_size};
pub use tiff::{Pixels, TiffInfo, write_tiff};
pub(crate) use write::write_replacing;

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("image is too large for JPEG ({0}x{1}, max 65535)")]
    TooLarge(u32, u32),
    #[error("image is too large for a TIFF file ({0}x{1}, at most 4 GB)")]
    TooLargeForTiff(u32, u32),
    #[error("the rendered pixels do not match the image size")]
    PixelCount,
    #[error("refusing to overwrite a RAW original: {0}")]
    WouldOverwriteRaw(String),
    #[error("could not write the JPEG: {0}")]
    Encode(#[from] jpeg_encoder::EncodingError),
    #[error("could not write the file: {0}")]
    Io(#[from] std::io::Error),
    #[error(
        "cannot fit the image in {limit_kb} KB, even at the lowest quality (smallest is {smallest_kb} KB)"
    )]
    CannotFitLimit { limit_kb: u32, smallest_kb: u32 },
}

#[cfg(test)]
mod tests;
