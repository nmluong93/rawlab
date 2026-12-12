//! Writing developed images to disk.

use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("image is too large for JPEG ({0}x{1}, max 65535)")]
    TooLarge(u32, u32),
    #[error("refusing to overwrite a RAW original: {0}")]
    WouldOverwriteRaw(String),
    #[error("could not write the JPEG: {0}")]
    Encode(#[from] jpeg_encoder::EncodingError),
}

const RAW_EXTENSIONS: &[&str] = &[
    "arw", "srf", "sr2", "cr2", "cr3", "crw", "nef", "nrw", "raf", "rw2", "orf", "pef", "dng", "rwl", "iiq",
    "3fr", "fff", "mos", "srw", "x3f", "erf", "kdc", "dcr", "mrw",
];

/// True if the path looks like a RAW original. Exports must never write over one.
pub fn is_raw_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RAW_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_raw_targets() {
        let err = write_jpeg(Path::new("/tmp/x.ARW"), 1, 1, &[0, 0, 0], PixelLayout::Rgb8, 90).unwrap_err();
        assert!(matches!(err, ExportError::WouldOverwriteRaw(_)));
    }

    #[test]
    fn writes_a_jpeg() {
        let path = std::env::temp_dir().join(format!("rawlab-export-{}.jpg", std::process::id()));
        let px = vec![128u8; 16 * 8 * 4];
        write_jpeg(&path, 16, 8, &px, PixelLayout::Rgba8, 90).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8]);
        let _ = std::fs::remove_file(path);
    }
}
