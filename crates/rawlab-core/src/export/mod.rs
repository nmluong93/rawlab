//! Writing developed images to disk: the export size, JPEG encoding, and what is embedded
//! beside the pixels (an ICC color profile and the photo's metadata).
//!
//! - `size`: [`Resize`] and the export size.
//! - `jpeg`: [`JpegSettings`], quality levels, size limits and writing the file.
//! - `icc`: the ICC profile of the output color space.
//! - `exif`: the EXIF block (camera, lens, exposure, capture time, creator and copyright).

mod exif;
mod icc;
mod jpeg;
mod size;

pub use crate::decode::is_raw_path;
pub use crate::develop::OutputSpace;
pub use exif::{MetadataInclude, MetadataOptions, exif_block};
pub use icc::{icc_profile, srgb_profile};
pub use jpeg::{
    Embedded, JpegSettings, PixelLayout, encode_jpeg, encode_with_settings, lightroom_quality_level,
    lightroom_quality_to_encoder, write_jpeg, write_jpeg_with_settings,
};
pub use size::{MEGAPIXELS_RANGE, PERCENTAGE_RANGE, Resize, export_size, output_size};

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("image is too large for JPEG ({0}x{1}, max 65535)")]
    TooLarge(u32, u32),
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
