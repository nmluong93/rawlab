//! The EXIF block written into exported files: camera, lens, exposure and capture time from
//! the original, plus the creator and copyright, filtered by the export's "Include" choice.
//! Location (GPS) is never written.

use serde::{Deserialize, Serialize};

use crate::decode::{PhotoMetadata, Ratio};
use crate::develop::OutputSpace;

/// Which metadata an export keeps, as in Lightroom's Metadata section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetadataInclude {
    /// Camera, lens, exposure, capture time, creator and copyright.
    #[default]
    All,
    /// Everything except the camera, lens and exposure settings.
    AllExceptCameraInfo,
    /// Only the creator and copyright.
    CopyrightOnly,
}

impl MetadataInclude {
    pub const ALL: [MetadataInclude; 3] = [
        MetadataInclude::All,
        MetadataInclude::AllExceptCameraInfo,
        MetadataInclude::CopyrightOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MetadataInclude::All => "All metadata",
            MetadataInclude::AllExceptCameraInfo => "All except camera info",
            MetadataInclude::CopyrightOnly => "Copyright & creator only",
        }
    }
}

/// The export dialog's Metadata section.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataOptions {
    pub include: MetadataInclude,
    /// Written as the creator (EXIF Artist). Blank keeps the one the camera wrote.
    pub creator: String,
    /// Written as the copyright notice. Blank keeps the one the camera wrote.
    pub copyright: String,
}

/// Longest text written for one field, in bytes, so the block always fits in a JPEG segment.
const MAX_TEXT: usize = 4096;

/// The EXIF block (a little-endian TIFF structure, without the "Exif" header) for a file of
/// `size` pixels in `space` developed from `photo`. The pixels are already upright, so the
/// orientation is always "normal".
pub fn exif_block(
    photo: &PhotoMetadata,
    options: &MetadataOptions,
    size: (u32, u32),
    space: OutputSpace,
) -> Vec<u8> {
    let (mut ifd0, exif) = exif_fields(photo, options, size, space);
    // IFD0 is at offset 8 and the Exif IFD right after it; IFD0's length does not depend on
    // the pointer's value.
    ifd0.push((EXIF_IFD, Value::Long(0)));
    let ifd0_len = ifd_bytes(&ifd0, 8).len() as u32;
    ifd0.last_mut().expect("pushed above").1 = Value::Long(8 + ifd0_len);
    let mut out = TIFF_HEADER.to_vec();
    out.extend(ifd_bytes(&ifd0, 8));
    out.extend(ifd_bytes(&exif, 8 + ifd0_len));
    out
}

/// A little-endian TIFF header whose first IFD starts at offset 8.
pub(super) const TIFF_HEADER: &[u8; 8] = b"II*\0\x08\0\0\0";

/// The tag in IFD0 that points to the Exif IFD.
pub(super) const EXIF_IFD: u16 = 0x8769;

/// One IFD's fields: tag and value.
pub(super) type Fields = Vec<(u16, Value)>;

/// The metadata fields of IFD0 (camera, software, creator, copyright) and of the Exif IFD,
/// without the pointer between them. A TIFF file adds its image fields to the first.
pub(super) fn exif_fields(
    photo: &PhotoMetadata,
    options: &MetadataOptions,
    size: (u32, u32),
    space: OutputSpace,
) -> (Fields, Fields) {
    let camera = options.include == MetadataInclude::All;
    let dated = options.include != MetadataInclude::CopyrightOnly;
    let pick = |typed: &str, camera_value: &Option<String>| {
        let typed = typed.trim();
        if typed.is_empty() {
            camera_value.clone()
        } else {
            Some(typed.to_string())
        }
    };
    let mut ifd0 = Vec::new();
    if camera {
        push_text(&mut ifd0, 0x010F, Some(&photo.make));
        push_text(&mut ifd0, 0x0110, Some(&photo.model));
    }
    ifd0.push((0x0112, Value::Short(1)));
    push_text(&mut ifd0, 0x0131, Some("rawlab"));
    push_text(
        &mut ifd0,
        0x013B,
        pick(&options.creator, &photo.artist).as_deref(),
    );
    push_text(
        &mut ifd0,
        0x8298,
        pick(&options.copyright, &photo.copyright).as_deref(),
    );

    let mut exif = Vec::new();
    if camera {
        let rational = |r: Option<Ratio<u32>>| r.map(|r| Value::Rational(r.num, r.den));
        exif.extend(rational(photo.exposure_time).map(|v| (0x829A, v)));
        exif.extend(rational(photo.f_number).map(|v| (0x829D, v)));
        exif.extend(
            photo
                .iso
                .map(|v| (0x8827, Value::Short(v.min(u16::MAX as u32) as u16))),
        );
    }
    exif.push((0x9000, Value::Undefined(b"0232".to_vec())));
    if dated {
        push_text(&mut exif, 0x9003, photo.captured.as_deref());
    }
    if camera {
        exif.extend(
            photo
                .exposure_bias
                .map(|r| (0x9204, Value::SRational(r.num, r.den))),
        );
        exif.extend(
            photo
                .focal_length
                .map(|r| (0x920A, Value::Rational(r.num, r.den))),
        );
    }
    // Color space 1 is sRGB; any other space is "uncalibrated" (0xFFFF), and the embedded ICC
    // profile says which.
    let color_space = if space == OutputSpace::Srgb { 1 } else { 0xFFFF };
    exif.push((0xA001, Value::Short(color_space)));
    exif.push((0xA002, Value::Long(size.0)));
    exif.push((0xA003, Value::Long(size.1)));
    if camera {
        push_text(&mut exif, 0xA434, photo.lens.as_deref());
    }

    (ifd0, exif)
}

/// One TIFF field value.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Ascii(Vec<u8>),
    Bytes(Vec<u8>),
    Short(u16),
    Shorts(Vec<u16>),
    Long(u32),
    Longs(Vec<u32>),
    Rational(u32, u32),
    SRational(i32, i32),
    Rationals(Vec<(u32, u32)>),
    SRationals(Vec<(i32, i32)>),
    Undefined(Vec<u8>),
}

impl Value {
    /// TIFF type code and value count.
    fn kind(&self) -> (u16, u32) {
        match self {
            Value::Ascii(b) => (2, b.len() as u32),
            Value::Bytes(b) => (1, b.len() as u32),
            Value::Short(_) => (3, 1),
            Value::Shorts(v) => (3, v.len() as u32),
            Value::Long(_) => (4, 1),
            Value::Longs(v) => (4, v.len() as u32),
            Value::Rational(..) => (5, 1),
            Value::SRational(..) => (10, 1),
            Value::Rationals(v) => (5, v.len() as u32),
            Value::SRationals(v) => (10, v.len() as u32),
            Value::Undefined(b) => (7, b.len() as u32),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        match self {
            Value::Ascii(b) | Value::Bytes(b) | Value::Undefined(b) => b.clone(),
            Value::Short(v) => v.to_le_bytes().to_vec(),
            Value::Shorts(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            Value::Long(v) => v.to_le_bytes().to_vec(),
            Value::Longs(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
            Value::Rational(n, d) => [n.to_le_bytes(), d.to_le_bytes()].concat(),
            Value::SRational(n, d) => [n.to_le_bytes(), d.to_le_bytes()].concat(),
            Value::Rationals(v) => v
                .iter()
                .flat_map(|(n, d)| [n.to_le_bytes(), d.to_le_bytes()].concat())
                .collect(),
            Value::SRationals(v) => v
                .iter()
                .flat_map(|(n, d)| [n.to_le_bytes(), d.to_le_bytes()].concat())
                .collect(),
        }
    }
}

/// Add an ASCII field (UTF-8, as current readers accept), unless the text is missing or blank.
fn push_text(entries: &mut Vec<(u16, Value)>, tag: u16, text: Option<&str>) {
    let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
        return;
    };
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut bytes: Vec<u8> = text[..end].bytes().filter(|&b| b != 0).collect();
    bytes.push(0);
    entries.push((tag, Value::Ascii(bytes)));
}

/// One IFD at `offset` from the start of the TIFF structure: the entry count, the entries in
/// tag order, a zero "next IFD" pointer, then the values longer than four bytes.
pub(super) fn ifd_bytes(entries: &[(u16, Value)], offset: u32) -> Vec<u8> {
    let mut entries: Vec<&(u16, Value)> = entries.iter().collect();
    entries.sort_by_key(|(tag, _)| *tag);
    let table_len = 2 + entries.len() * 12 + 4;
    let mut table = Vec::with_capacity(table_len);
    let mut data = Vec::new();
    table.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, value) in entries {
        let (kind, count) = value.kind();
        let bytes = value.bytes();
        table.extend_from_slice(&tag.to_le_bytes());
        table.extend_from_slice(&kind.to_le_bytes());
        table.extend_from_slice(&count.to_le_bytes());
        if bytes.len() <= 4 {
            let mut inline = [0u8; 4];
            inline[..bytes.len()].copy_from_slice(&bytes);
            table.extend_from_slice(&inline);
        } else {
            let at = offset + (table_len + data.len()) as u32;
            table.extend_from_slice(&at.to_le_bytes());
            data.extend_from_slice(&bytes);
            // Values start on a word boundary.
            if data.len() % 2 == 1 {
                data.push(0);
            }
        }
    }
    table.extend_from_slice(&0u32.to_le_bytes());
    table.extend(data);
    table
}
