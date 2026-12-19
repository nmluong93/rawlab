//! JPEG files: the settings, Lightroom's quality levels, the file size limit and writing the
//! file without ever replacing a RAW original.

use std::path::Path;

use super::{ExportError, OutputSpace, Resize, is_raw_path};

/// JPEG export settings, laid out like Lightroom's export dialog.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct JpegSettings {
    /// Lightroom's 0..100 quality slider. See [`lightroom_quality_to_encoder`].
    pub quality: u8,
    /// "Limit file size to" this many kilobytes (1 KB = 1024 bytes), when set.
    pub limit_kb: Option<u32>,
    pub resize: Resize,
    /// "Don't enlarge": never make the image larger than the full size.
    pub dont_enlarge: bool,
    /// Resolution stored in the file, in pixels per inch (Lightroom default 240).
    pub ppi: u16,
    /// The color space the pixels are written in; its ICC profile is embedded.
    pub color_space: OutputSpace,
}

impl Default for JpegSettings {
    fn default() -> Self {
        Self {
            quality: 100,
            limit_kb: None,
            resize: Resize::None,
            dont_enlarge: true,
            ppi: 240,
            color_space: OutputSpace::Srgb,
        }
    }
}

/// Lightroom groups its 0..100 quality slider into 13 levels (0-7, 8-15, ..., 93-100): moving
/// the slider within a group does not change the file. This returns the level, 0..=12.
pub fn lightroom_quality_level(quality: u8) -> u8 {
    const STARTS: [u8; 13] = [0, 8, 16, 24, 31, 39, 47, 54, 62, 70, 77, 85, 93];
    STARTS.iter().rposition(|&s| quality.min(100) >= s).unwrap_or(0) as u8
}

/// Encoder quality (1..100) for each Lightroom level. Adobe does not publish its tables, so these
/// are spread to give the same feel: level 12 is near-lossless, level 0 is heavily compressed.
const LEVEL_TO_ENCODER: [u8; 13] = [10, 20, 30, 40, 50, 57, 64, 71, 78, 85, 90, 95, 100];

/// Encoder quality for a Lightroom quality slider value.
pub fn lightroom_quality_to_encoder(quality: u8) -> u8 {
    LEVEL_TO_ENCODER[lightroom_quality_level(quality) as usize]
}

/// What is embedded in a file beside the pixels.
#[derive(Debug, Clone, Copy, Default)]
pub struct Embedded<'a> {
    /// ICC profile of the pixels' color space.
    pub icc: Option<&'a [u8]>,
    /// EXIF block (a TIFF structure, see [`super::exif_block`]).
    pub exif: Option<&'a [u8]>,
}

/// Encode 8-bit sRGB pixels to JPEG bytes in memory, at encoder quality `quality` (1..100).
pub fn encode_jpeg(
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    quality: u8,
    ppi: u16,
) -> Result<Vec<u8>, ExportError> {
    encode_jpeg_embedding(width, height, pixels, layout, quality, ppi, Embedded::default())
}

/// [`encode_jpeg`], with an ICC profile and EXIF block in the file.
fn encode_jpeg_embedding(
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    quality: u8,
    ppi: u16,
    embedded: Embedded,
) -> Result<Vec<u8>, ExportError> {
    if width > u16::MAX as u32 || height > u16::MAX as u32 {
        return Err(ExportError::TooLarge(width, height));
    }
    let mut out = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut out, quality.clamp(1, 100));
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    enc.set_density(jpeg_encoder::PixelDensity::dpi(ppi.max(1)));
    if let Some(exif) = embedded.exif {
        enc.add_exif_metadata(exif)?;
    }
    if let Some(icc) = embedded.icc {
        enc.add_icc_profile(icc)?;
    }
    let ct = match layout {
        PixelLayout::Rgb8 => jpeg_encoder::ColorType::Rgb,
        PixelLayout::Rgba8 => jpeg_encoder::ColorType::Rgba,
    };
    enc.encode(pixels, width as u16, height as u16, ct)?;
    Ok(out)
}

/// Encode with the export settings' quality and size limit (the pixels are already resized).
/// With a limit, picks the highest encoder quality, up to the slider's, whose file fits, as
/// Lightroom does. Returns the bytes and the encoder quality used.
pub fn encode_with_settings(
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    settings: &JpegSettings,
    embedded: Embedded,
) -> Result<(Vec<u8>, u8), ExportError> {
    let top = lightroom_quality_to_encoder(settings.quality);
    let enc = |q: u8| encode_jpeg_embedding(width, height, pixels, layout, q, settings.ppi, embedded);
    let Some(limit_kb) = settings.limit_kb else {
        return Ok((enc(top)?, top));
    };
    let limit = limit_kb as usize * 1024;
    let first = enc(top)?;
    if first.len() <= limit {
        return Ok((first, top));
    }
    // File size grows with quality, so binary search for the highest quality that fits.
    let (mut lo, mut hi) = (1u8, top - 1);
    let mut best: Option<(Vec<u8>, u8)> = None;
    let mut smallest = first.len();
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let bytes = enc(mid)?;
        smallest = smallest.min(bytes.len());
        if bytes.len() <= limit {
            best = Some((bytes, mid));
            lo = mid + 1;
        } else if mid == 1 {
            break;
        } else {
            hi = mid - 1;
        }
    }
    best.ok_or(ExportError::CannotFitLimit {
        limit_kb,
        smallest_kb: smallest.div_ceil(1024) as u32,
    })
}

/// Encode with `settings`, embed `embedded` and write the file. Refuses RAW extensions.
pub fn write_jpeg_with_settings(
    path: &Path,
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    settings: &JpegSettings,
    embedded: Embedded,
) -> Result<u8, ExportError> {
    if is_raw_path(path) {
        return Err(ExportError::WouldOverwriteRaw(path.display().to_string()));
    }
    let (bytes, q) = encode_with_settings(width, height, pixels, layout, settings, embedded)?;
    write_replacing(path, &bytes)?;
    Ok(q)
}

/// Write `bytes` to `path` through a temporary file next to it, then rename it into place. If
/// the write fails part way (a full disk), a file already at `path` is left as it was.
pub(super) fn write_replacing(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Pixel layout of the buffer passed to [`write_jpeg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelLayout {
    Rgb8,
    Rgba8,
}

/// Encode 8-bit sRGB pixels as a JPEG file. `quality` is 1..100.
pub fn write_jpeg(
    path: &Path,
    width: u32,
    height: u32,
    pixels: &[u8],
    layout: PixelLayout,
    quality: u8,
) -> Result<(), ExportError> {
    if is_raw_path(path) {
        return Err(ExportError::WouldOverwriteRaw(path.display().to_string()));
    }
    if width > u16::MAX as u32 || height > u16::MAX as u32 {
        return Err(ExportError::TooLarge(width, height));
    }
    let mut enc = jpeg_encoder::Encoder::new_file(path, quality.clamp(1, 100))?;
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    let ct = match layout {
        PixelLayout::Rgb8 => jpeg_encoder::ColorType::Rgb,
        PixelLayout::Rgba8 => jpeg_encoder::ColorType::Rgba,
    };
    enc.encode(pixels, width as u16, height as u16, ct)?;
    Ok(())
}
