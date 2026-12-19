//! TIFF files: uncompressed baseline RGB at 8 or 16 bits per channel, with the color profile
//! and the same EXIF metadata as a JPEG.

use std::path::Path;

use super::exif::{EXIF_IFD, Fields, TIFF_HEADER, Value, exif_fields, ifd_bytes};
use super::jpeg::write_replacing;
use super::{ExportError, MetadataOptions, OutputSpace, is_raw_path};
use crate::decode::PhotoMetadata;

/// Developed pixels read back from the GPU: RGBA, 8 or 16 bits per channel, rows top first.
#[derive(Debug, Clone, Copy)]
pub enum Pixels<'a> {
    Rgba8(&'a [u8]),
    Rgba16(&'a [u16]),
}

/// What a TIFF carries beside the pixels.
#[derive(Debug, Clone, Copy)]
pub struct TiffInfo<'a> {
    pub ppi: u16,
    pub space: OutputSpace,
    pub icc: &'a [u8],
    pub photo: &'a PhotoMetadata,
    pub metadata: &'a MetadataOptions,
}

/// Rows per strip are chosen so a strip holds about this many bytes, as readers expect.
const STRIP_BYTES: usize = 64 * 1024;

/// The TIFF file for `width` x `height` `pixels` (alpha is dropped), in memory.
pub fn encode_tiff(width: u32, height: u32, pixels: Pixels, info: &TiffInfo) -> Result<Vec<u8>, ExportError> {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let (bits, len) = match pixels {
        Pixels::Rgba8(p) => (8u16, p.len()),
        Pixels::Rgba16(p) => (16, p.len()),
    };
    if len != w * h * 4 {
        return Err(ExportError::PixelCount);
    }
    let row_bytes = w * 3 * bits as usize / 8;
    let data_len = row_bytes as u64 * h as u64;
    // Offsets are 32-bit; leave room for the header and tags.
    if data_len > u32::MAX as u64 - (1 << 20) {
        return Err(ExportError::TooLargeForTiff(width, height));
    }
    let rows_per_strip = (STRIP_BYTES / row_bytes).clamp(1, h);
    let strips = h.div_ceil(rows_per_strip);
    let counts: Vec<u32> = (0..strips)
        .map(|s| ((rows_per_strip.min(h - s * rows_per_strip)) * row_bytes) as u32)
        .collect();

    let (meta0, exif) = exif_fields(info.photo, info.metadata, (width, height), info.space);
    let ifd0 = |data_at: u32, exif_at: u32| -> Fields {
        let mut offsets = Vec::with_capacity(strips);
        let mut at = data_at;
        for c in &counts {
            offsets.push(at);
            at += c;
        }
        let mut f = vec![
            (256, Value::Long(width)),
            (257, Value::Long(height)),
            (258, Value::Shorts(vec![bits; 3])),
            (259, Value::Short(1)), // no compression
            (262, Value::Short(2)), // RGB
            (273, Value::Longs(offsets)),
            (277, Value::Short(3)),
            (278, Value::Long(rows_per_strip as u32)),
            (279, Value::Longs(counts.clone())),
            (282, Value::Rational(info.ppi.max(1) as u32, 1)),
            (283, Value::Rational(info.ppi.max(1) as u32, 1)),
            (284, Value::Short(1)), // chunky: RGBRGB...
            (296, Value::Short(2)), // inches
            (34675, Value::Undefined(info.icc.to_vec())),
            (EXIF_IFD, Value::Long(exif_at)),
        ];
        f.extend(meta0.iter().cloned());
        f
    };
    // The IFDs' lengths do not depend on the offsets in them, so measure with zeros first.
    let ifd0_len = ifd_bytes(&ifd0(0, 0), 8).len() as u32;
    let exif_at = 8 + ifd0_len;
    let exif_bytes = ifd_bytes(&exif, exif_at);
    let data_at = (exif_at + exif_bytes.len() as u32).next_multiple_of(2);

    let mut out = Vec::with_capacity(data_at as usize + data_len as usize);
    out.extend_from_slice(TIFF_HEADER);
    out.extend(ifd_bytes(&ifd0(data_at, exif_at), 8));
    out.extend(exif_bytes);
    out.resize(data_at as usize, 0);
    match pixels {
        Pixels::Rgba8(p) => {
            for px in p.as_chunks::<4>().0 {
                out.extend_from_slice(&px[..3]);
            }
        }
        Pixels::Rgba16(p) => {
            for px in p.as_chunks::<4>().0 {
                for c in &px[..3] {
                    out.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
    }
    Ok(out)
}

/// Encode and write a TIFF file. Refuses RAW extensions; never leaves a half-written file.
pub fn write_tiff(
    path: &Path,
    width: u32,
    height: u32,
    pixels: Pixels,
    info: &TiffInfo,
) -> Result<(), ExportError> {
    if is_raw_path(path) {
        return Err(ExportError::WouldOverwriteRaw(path.display().to_string()));
    }
    let bytes = encode_tiff(width, height, pixels, info)?;
    write_replacing(path, &bytes)?;
    Ok(())
}
