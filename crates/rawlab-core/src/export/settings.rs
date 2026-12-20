//! The export's file settings: format (JPEG or TIFF), bit depth, quality, size limit, sizing,
//! resolution, color space and output sharpening.

use serde::{Deserialize, Serialize};

use super::{OutputSharpening, OutputSpace, Resize};

/// The file format, as in Lightroom's Image Format menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileFormat {
    #[default]
    Jpeg,
    /// Uncompressed baseline TIFF, for printing or editing in another app.
    Tiff,
}

impl FileFormat {
    pub const ALL: [FileFormat; 2] = [FileFormat::Jpeg, FileFormat::Tiff];

    pub fn label(self) -> &'static str {
        match self {
            FileFormat::Jpeg => "JPEG",
            FileFormat::Tiff => "TIFF",
        }
    }

    /// The file name extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            FileFormat::Jpeg => "jpg",
            FileFormat::Tiff => "tif",
        }
    }
}

/// Bits per channel of a TIFF (JPEG is always 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BitDepth {
    Eight,
    #[default]
    Sixteen,
}

impl BitDepth {
    pub const ALL: [BitDepth; 2] = [BitDepth::Sixteen, BitDepth::Eight];

    pub fn label(self) -> &'static str {
        match self {
            BitDepth::Eight => "8 bits/component",
            BitDepth::Sixteen => "16 bits/component",
        }
    }

    pub fn bits(self) -> u16 {
        match self {
            BitDepth::Eight => 8,
            BitDepth::Sixteen => 16,
        }
    }
}

/// The export's File Settings, Image Sizing and Output Sharpening, laid out like Lightroom's export dialog.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FileSettings {
    /// JPEG or TIFF.
    pub format: FileFormat,
    /// TIFF only: 8 or 16 bits per channel.
    pub bit_depth: BitDepth,
    /// JPEG only: Lightroom's 0..100 quality slider. See [`super::lightroom_quality_to_encoder`].
    pub quality: u8,
    /// JPEG only: "Limit file size to" this many kilobytes (1 KB = 1024 bytes), when set.
    pub limit_kb: Option<u32>,
    pub resize: Resize,
    /// "Don't enlarge": never make the image larger than the full size.
    pub dont_enlarge: bool,
    /// Resolution stored in the file, in pixels per inch (Lightroom default 240).
    pub ppi: u16,
    /// The color space the pixels are written in; its ICC profile is embedded.
    pub color_space: OutputSpace,
    /// Output Sharpening, applied to the pixels at their final size (off by default).
    pub sharpening: OutputSharpening,
}

impl Default for FileSettings {
    fn default() -> Self {
        Self {
            format: FileFormat::Jpeg,
            bit_depth: BitDepth::Sixteen,
            quality: 100,
            limit_kb: None,
            resize: Resize::None,
            dont_enlarge: true,
            ppi: 240,
            color_space: OutputSpace::Srgb,
            sharpening: OutputSharpening::default(),
        }
    }
}

impl FileSettings {
    /// Whether the file holds 16 bits per channel, so the render is read back at 16 bits.
    pub fn sixteen_bit(&self) -> bool {
        self.format == FileFormat::Tiff && self.bit_depth == BitDepth::Sixteen
    }

    /// The file size limit, which only a JPEG has.
    pub fn size_limit_kb(&self) -> Option<u32> {
        self.limit_kb.filter(|_| self.format == FileFormat::Jpeg)
    }
}
