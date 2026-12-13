//! Finding Sony's lens correction tags (0x7032, 0x7035, 0x7037) in an ARW. Sony writes them
//! next to the raw image data, in IFD0 or a SubIFD depending on the model.

use std::io::Cursor;

use rawler::formats::tiff::reader::TiffReader;
use rawler::formats::tiff::{GenericTiffReader, Value};
use rawler::tags::{ExifTag, TiffCommonTag};

use super::profile::LensProfile;

/// The lens profile stored in a Sony ARW's bytes, if it has one. Any parse problem gives
/// `None`: a missing profile only means the profile checkbox has nothing to apply.
pub(crate) fn read_sony_profile(file: &[u8]) -> Option<LensProfile> {
    let mut cursor = Cursor::new(file);
    let tiff = GenericTiffReader::new(
        &mut cursor,
        0,
        0,
        None,
        &[
            TiffCommonTag::SubIFDs as u16,
            TiffCommonTag::ExifIFDPointer as u16,
        ],
    )
    .ok()?;
    let read = |tag: ExifTag| -> Option<Vec<i32>> {
        tiff.file()
            .chain
            .iter()
            .find_map(|ifd| ifd.find_first_ifd_with_tag(tag))
            .and_then(|ifd| ifd.get_entry(tag))
            .and_then(|e| integers(&e.value))
    };
    let distortion = read(ExifTag::DistortionCorrParams)?;
    let ca = read(ExifTag::ChromaticAberrationCorrParams);
    let vignetting = read(ExifTag::VignettingCorrParams);
    LensProfile::from_sony(&distortion, ca.as_deref(), vignetting.as_deref())
}

/// A tag's values as signed integers. Sony stores these as SSHORT; a file that stores them
/// unsigned holds the same bits.
fn integers(v: &Value) -> Option<Vec<i32>> {
    Some(match v {
        Value::SShort(v) => v.iter().map(|&x| x as i32).collect(),
        Value::Short(v) => v.iter().map(|&x| x as i16 as i32).collect(),
        Value::SLong(v) => v.clone(),
        Value::Long(v) => v.iter().map(|&x| x as i32).collect(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_tiff_bytes_have_no_profile() {
        assert!(read_sony_profile(b"").is_none());
        assert!(read_sony_profile(b"not a tiff file at all").is_none());
        let junk = [b"II*\0\x08\0\0\0".to_vec(), vec![0xAB; 256]].concat();
        assert!(read_sony_profile(&junk).is_none());
    }

    #[test]
    fn signed_and_unsigned_shorts_read_the_same() {
        assert_eq!(integers(&Value::SShort(vec![2, -5])), Some(vec![2, -5]));
        assert_eq!(integers(&Value::Short(vec![2, 0xFFFB])), Some(vec![2, -5]));
        assert_eq!(integers(&Value::Byte(vec![1])), None);
    }

    /// A minimal little-endian TIFF with the three tags in IFD0, as an ARW stores them.
    fn tiff_with_tags() -> Vec<u8> {
        let arrays: [(u16, Vec<i16>); 3] = [
            (0x7032, vec![2, 0, 100]),
            (0x7035, vec![4, 0, 10, 0, -10]),
            (0x7037, vec![2, 0, -200]),
        ];
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        let n = arrays.len() as u16;
        let mut data_at = 8 + 2 + 12 * n as u32 + 4;
        let mut data = Vec::new();
        out.extend(n.to_le_bytes());
        for (tag, vals) in &arrays {
            out.extend(tag.to_le_bytes());
            out.extend(8u16.to_le_bytes()); // SSHORT
            out.extend((vals.len() as u32).to_le_bytes());
            out.extend(data_at.to_le_bytes());
            for v in vals {
                data.extend(v.to_le_bytes());
            }
            data_at += 2 * vals.len() as u32;
        }
        out.extend(0u32.to_le_bytes());
        out.extend(data);
        out
    }

    #[test]
    fn reads_tags_from_ifd0() {
        let p = read_sony_profile(&tiff_with_tags()).expect("profile");
        assert_eq!(p.knots.len(), 2);
        assert_eq!(p.distortion[1], 1.0 - 200.0 / 16384.0);
        assert_eq!(p.ca_blue[1], 1.0 - 10.0 / 2f32.powi(21));
        assert!(p.vignetting[1] < 1.0);
    }
}
