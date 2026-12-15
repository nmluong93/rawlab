//! Reading DCP camera profile files (the DNG profile format): the camera they are for, their
//! name, forward matrices, hue/saturation maps, look table, tone curve and exposure offset.
//! Only the profile is read; nothing is ever written to the file.

use std::path::Path;
use std::sync::Arc;

use crate::color::Mat3;
use crate::develop::{PROFILE_MAX_ENTRIES, ProfileTable};

/// A camera profile read from a DCP file.
#[derive(Debug, Clone, PartialEq)]
pub struct Dcp {
    /// The profile's name, as listed in the Profile menu and stored in recipes.
    pub name: String,
    /// The camera it was made for (`UniqueCameraModel`, such as "Sony ILCE-7M2").
    pub camera: String,
    /// EXIF light source codes of the two calibrations (0 when absent).
    pub illuminants: [u16; 2],
    /// White-balanced camera RGB to CIE XYZ (D50), per calibration.
    pub forward: [Option<Mat3>; 2],
    /// Hue/saturation/value map per calibration, applied before exposure.
    pub hue_sat: [Option<Arc<ProfileTable>>; 2],
    /// Look table, applied after exposure.
    pub look: Option<Arc<ProfileTable>>,
    /// Tone curve points (x, y) on linear 0..1, applied to luminance.
    pub tone_curve: Option<Vec<(f32, f32)>>,
    /// Exposure the profile adds, in stops.
    pub exposure_offset: f32,
}

#[derive(Debug, thiserror::Error)]
pub enum DcpError {
    #[error("could not read the profile: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a DCP camera profile")]
    NotDcp,
    #[error("damaged profile: {0}")]
    Damaged(&'static str),
    #[error("the profile has no name or camera")]
    Unnamed,
    #[error("the profile's tables are larger than rawlab supports")]
    TooLarge,
}

/// DNG and EXIF tags a DCP uses.
mod tag {
    pub const UNIQUE_CAMERA_MODEL: u16 = 50708;
    pub const ILLUMINANT_1: u16 = 50778;
    pub const ILLUMINANT_2: u16 = 50779;
    pub const FORWARD_MATRIX_1: u16 = 50964;
    pub const FORWARD_MATRIX_2: u16 = 50965;
    pub const PROFILE_NAME: u16 = 50936;
    pub const HUE_SAT_DIMS: u16 = 50937;
    pub const HUE_SAT_DATA_1: u16 = 50938;
    pub const HUE_SAT_DATA_2: u16 = 50939;
    pub const TONE_CURVE: u16 = 50940;
    pub const LOOK_DIMS: u16 = 50981;
    pub const LOOK_DATA: u16 = 50982;
    pub const HUE_SAT_ENCODING: u16 = 51107;
    pub const LOOK_ENCODING: u16 = 51108;
    pub const EXPOSURE_OFFSET: u16 = 51109;
}

/// TIFF magic numbers: DCP files use "CR"; a plain TIFF number is accepted too.
const DCP_MAGIC: u16 = 0x4352;
const TIFF_MAGIC: u16 = 42;

/// Read a DCP file.
pub fn read_dcp_file(path: &Path) -> Result<Dcp, DcpError> {
    read_dcp(&std::fs::read(path)?)
}

/// Parse DCP bytes.
pub fn read_dcp(bytes: &[u8]) -> Result<Dcp, DcpError> {
    let t = Tiff::new(bytes)?;
    let text = |tag| t.find(tag).and_then(|e| t.ascii(&e));
    let (Some(name), Some(camera)) = (text(tag::PROFILE_NAME), text(tag::UNIQUE_CAMERA_MODEL)) else {
        return Err(DcpError::Unnamed);
    };
    let number = |tag| t.find(tag).and_then(|e| t.numbers(&e)?.first().copied());
    let matrix = |tag| -> Option<Mat3> {
        let v = t.numbers(&t.find(tag)?)?;
        (v.len() == 9).then(|| [[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]])
    };
    let dims = |tag| -> Option<[u32; 3]> {
        let v = t.numbers(&t.find(tag)?)?;
        (v.len() >= 2).then(|| [v[0] as u32, v[1] as u32, v.get(2).map_or(1, |&d| d as u32)])
    };
    let srgb = |tag| number(tag) == Some(1.0);
    let table = |dims: Option<[u32; 3]>, tag, srgb_values| -> Result<Option<Arc<ProfileTable>>, DcpError> {
        let (Some([hd, sd, vd]), Some(e)) = (dims, t.find(tag)) else {
            return Ok(None);
        };
        let data = t.numbers(&e).ok_or(DcpError::Damaged("table data"))?;
        if hd == 0 || sd == 0 {
            return Err(DcpError::Damaged("table size"));
        }
        // The sizes come from the file: multiply with checks so a damaged
        // file cannot overflow.
        let n = (hd as usize)
            .checked_mul(sd as usize)
            .and_then(|x| x.checked_mul((vd as usize).max(1)))
            .filter(|&n| n <= PROFILE_MAX_ENTRIES)
            .ok_or(DcpError::TooLarge)?;
        if data.len() < n * 3 {
            return Err(DcpError::Damaged("table data is short"));
        }
        Ok(Some(Arc::new(ProfileTable {
            hue_divs: hd,
            sat_divs: sd,
            val_divs: vd.max(1),
            srgb_values,
            entries: data.as_chunks::<3>().0.iter().take(n).copied().collect(),
        })))
    };
    let hs_dims = dims(tag::HUE_SAT_DIMS);
    let hs_srgb = srgb(tag::HUE_SAT_ENCODING);
    let hue_sat = [
        table(hs_dims, tag::HUE_SAT_DATA_1, hs_srgb)?,
        table(hs_dims, tag::HUE_SAT_DATA_2, hs_srgb)?,
    ];
    let look = table(dims(tag::LOOK_DIMS), tag::LOOK_DATA, srgb(tag::LOOK_ENCODING))?;
    // One blended HueSatMap and the look table share the GPU buffer.
    let size = |t: &Option<Arc<ProfileTable>>| t.as_ref().map_or(0, |t| t.entries.len());
    if size(&hue_sat[0]).max(size(&hue_sat[1])) + size(&look) > PROFILE_MAX_ENTRIES {
        return Err(DcpError::TooLarge);
    }
    let tone_curve = t
        .find(tag::TONE_CURVE)
        .and_then(|e| t.numbers(&e))
        .filter(|v| v.len() >= 4)
        .map(|v| {
            // Sorted by input, so a lookup can search it; non-finite points are dropped.
            let mut pts: Vec<(f32, f32)> = v
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| (p[0], p[1]))
                .filter(|p| p.0.is_finite() && p.1.is_finite())
                .collect();
            pts.sort_by(|a, b| a.0.total_cmp(&b.0));
            pts
        })
        .filter(|pts| pts.len() >= 2);
    Ok(Dcp {
        name,
        camera,
        illuminants: [
            number(tag::ILLUMINANT_1).map_or(0, |v| v as u16),
            number(tag::ILLUMINANT_2).map_or(0, |v| v as u16),
        ],
        forward: [matrix(tag::FORWARD_MATRIX_1), matrix(tag::FORWARD_MATRIX_2)],
        hue_sat,
        look,
        tone_curve,
        exposure_offset: number(tag::EXPOSURE_OFFSET)
            .filter(|v| v.is_finite())
            .unwrap_or(0.0),
    })
}

/// One IFD entry: tag, type, count and where its value starts.
#[derive(Debug, Clone, Copy)]
struct Entry {
    kind: u16,
    count: usize,
    at: usize,
}

/// The parts of a TIFF reader a DCP needs: one IFD, numbers and text.
struct Tiff<'a> {
    b: &'a [u8],
    le: bool,
    entries: Vec<(u16, Entry)>,
}

impl<'a> Tiff<'a> {
    fn new(b: &'a [u8]) -> Result<Self, DcpError> {
        let le = match b.get(..2) {
            Some(b"II") => true,
            Some(b"MM") => false,
            _ => return Err(DcpError::NotDcp),
        };
        let mut t = Self {
            b,
            le,
            entries: Vec::new(),
        };
        let magic = t.u16(2).ok_or(DcpError::NotDcp)?;
        if magic != DCP_MAGIC && magic != TIFF_MAGIC {
            return Err(DcpError::NotDcp);
        }
        let ifd = t.u32(4).ok_or(DcpError::NotDcp)? as usize;
        let n = t.u16(ifd).ok_or(DcpError::Damaged("directory"))? as usize;
        for i in 0..n {
            let e = ifd + 2 + i * 12;
            let (Some(tag), Some(kind), Some(count)) = (t.u16(e), t.u16(e + 2), t.u32(e + 4)) else {
                return Err(DcpError::Damaged("directory entry"));
            };
            let size = type_size(kind).saturating_mul(count as usize);
            let at = if size <= 4 {
                e + 8
            } else {
                t.u32(e + 8).ok_or(DcpError::Damaged("directory entry"))? as usize
            };
            if at.checked_add(size).is_none_or(|end| end > b.len()) {
                return Err(DcpError::Damaged("value outside the file"));
            }
            t.entries.push((
                tag,
                Entry {
                    kind,
                    count: count as usize,
                    at,
                },
            ));
        }
        Ok(t)
    }

    fn find(&self, tag: u16) -> Option<Entry> {
        self.entries.iter().find(|(t, _)| *t == tag).map(|(_, e)| *e)
    }

    fn bytes<const N: usize>(&self, at: usize) -> Option<[u8; N]> {
        let mut a: [u8; N] = self.b.get(at..at.checked_add(N)?)?.try_into().ok()?;
        if !self.le {
            a.reverse();
        }
        Some(a)
    }

    fn u16(&self, at: usize) -> Option<u16> {
        self.bytes(at).map(u16::from_le_bytes)
    }

    fn u32(&self, at: usize) -> Option<u32> {
        self.bytes(at).map(u32::from_le_bytes)
    }

    fn ascii(&self, e: &Entry) -> Option<String> {
        let raw = self.b.get(e.at..e.at + e.count)?;
        let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
        let s = String::from_utf8_lossy(&raw[..end]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    /// The entry's values as numbers (integers, rationals and floats).
    fn numbers(&self, e: &Entry) -> Option<Vec<f32>> {
        (0..e.count)
            .map(|i| {
                let at = e.at + i * type_size(e.kind);
                match e.kind {
                    1 | 7 => self.b.get(at).map(|&v| v as f32),
                    6 => self.b.get(at).map(|&v| v as i8 as f32),
                    3 => self.u16(at).map(|v| v as f32),
                    8 => self.u16(at).map(|v| v as i16 as f32),
                    4 => self.u32(at).map(|v| v as f32),
                    9 => self.u32(at).map(|v| v as i32 as f32),
                    5 => Some(self.u32(at)? as f32 / self.u32(at + 4)?.max(1) as f32),
                    10 => {
                        let d = self.u32(at + 4)? as i32;
                        Some(self.u32(at)? as i32 as f32 / if d == 0 { 1.0 } else { d as f32 })
                    }
                    11 => self.u32(at).map(f32::from_bits),
                    12 => self.bytes::<8>(at).map(|b| f64::from_le_bytes(b) as f32),
                    _ => None,
                }
            })
            .collect()
    }
}

/// Bytes per value of a TIFF field type (0 for unknown types).
fn type_size(kind: u16) -> usize {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 => 8,
        _ => 0,
    }
}

/// Builds DCP bytes for tests and synthetic fixtures: one IFD, values after it.
pub(crate) mod write {
    /// A field value. Outside tests only text fields are written (`synthetic::profile_dcp`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub enum Value {
        Ascii(String),
        Short(u16),
        Long(Vec<u32>),
        SRational(Vec<f32>),
        Float(Vec<f32>),
    }

    pub fn dcp(fields: &[(u16, Value)], big_endian: bool) -> Vec<u8> {
        let mut fields: Vec<&(u16, Value)> = fields.iter().collect();
        fields.sort_by_key(|f| f.0);
        let ifd = 8u32;
        let data_start = ifd + 2 + 12 * fields.len() as u32 + 4;
        let mut head = Vec::new();
        let mut data: Vec<u8> = Vec::new();
        let w16 = |v: u16| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        let w32 = |v: u32| {
            if big_endian {
                v.to_be_bytes()
            } else {
                v.to_le_bytes()
            }
        };
        head.extend_from_slice(if big_endian { b"MM" } else { b"II" });
        head.extend_from_slice(&w16(0x4352));
        head.extend_from_slice(&w32(ifd));
        head.extend_from_slice(&w16(fields.len() as u16));
        for (tag, v) in fields {
            let (kind, count, bytes): (u16, usize, Vec<u8>) = match v {
                Value::Ascii(s) => {
                    let mut b = s.as_bytes().to_vec();
                    b.push(0);
                    (2, b.len(), b)
                }
                Value::Short(x) => (3, 1, w16(*x).to_vec()),
                Value::Long(xs) => (4, xs.len(), xs.iter().flat_map(|x| w32(*x)).collect()),
                Value::SRational(xs) => (
                    10,
                    xs.len(),
                    xs.iter()
                        .flat_map(|x| {
                            let mut b = w32((x * 10_000.0).round() as i32 as u32).to_vec();
                            b.extend_from_slice(&w32(10_000));
                            b
                        })
                        .collect(),
                ),
                Value::Float(xs) => (11, xs.len(), xs.iter().flat_map(|x| w32(x.to_bits())).collect()),
            };
            head.extend_from_slice(&w16(*tag));
            head.extend_from_slice(&w16(kind));
            head.extend_from_slice(&w32(count as u32));
            if bytes.len() <= 4 {
                let mut b = bytes.clone();
                b.resize(4, 0);
                head.extend_from_slice(&b);
            } else {
                head.extend_from_slice(&w32(data_start + data.len() as u32));
                data.extend_from_slice(&bytes);
            }
        }
        head.extend_from_slice(&w32(0));
        head.extend_from_slice(&data);
        head
    }
}

#[cfg(test)]
mod tests {
    use super::write::{Value, dcp};
    use super::*;

    fn fields(hd: u32, sd: u32, vd: u32) -> Vec<(u16, Value)> {
        let n = (hd * sd * vd) as usize;
        let table: Vec<f32> = (0..n).flat_map(|i| [i as f32, 1.1, 0.95]).collect();
        vec![
            (tag::PROFILE_NAME, Value::Ascii("Camera Vivid".into())),
            (tag::UNIQUE_CAMERA_MODEL, Value::Ascii("Sony ILCE-7M2".into())),
            (tag::ILLUMINANT_1, Value::Short(17)),
            (tag::ILLUMINANT_2, Value::Short(21)),
            (
                tag::FORWARD_MATRIX_1,
                Value::SRational(vec![0.7, 0.2, 0.05, 0.3, 0.8, -0.1, 0.0, -0.1, 0.9]),
            ),
            (tag::HUE_SAT_DIMS, Value::Long(vec![hd, sd, vd])),
            (tag::HUE_SAT_DATA_1, Value::Float(table.clone())),
            (tag::HUE_SAT_DATA_2, Value::Float(table)),
            (tag::LOOK_DIMS, Value::Long(vec![4, 2, 3])),
            (tag::LOOK_DATA, Value::Float([0.0, 1.0, 1.0].repeat(24))),
            (tag::LOOK_ENCODING, Value::Long(vec![1])),
            (tag::TONE_CURVE, Value::Float(vec![0.0, 0.0, 0.5, 0.6, 1.0, 1.0])),
            (tag::EXPOSURE_OFFSET, Value::SRational(vec![0.25])),
        ]
    }

    #[test]
    fn reads_every_part_of_a_profile_in_both_byte_orders() {
        for big_endian in [false, true] {
            let p = read_dcp(&dcp(&fields(6, 3, 1), big_endian)).unwrap();
            assert_eq!(p.name, "Camera Vivid");
            assert_eq!(p.camera, "Sony ILCE-7M2");
            assert_eq!(p.illuminants, [17, 21]);
            let fm = p.forward[0].unwrap();
            assert!((fm[1][2] + 0.1).abs() < 1e-4, "{fm:?}");
            assert!(p.forward[1].is_none());
            let hs = p.hue_sat[0].as_ref().unwrap();
            assert_eq!((hs.hue_divs, hs.sat_divs, hs.val_divs), (6, 3, 1));
            assert_eq!(hs.entries.len(), 18);
            assert_eq!(hs.entries[5], [5.0, 1.1, 0.95]);
            assert!(!hs.srgb_values);
            let look = p.look.as_ref().unwrap();
            assert_eq!((look.hue_divs, look.sat_divs, look.val_divs), (4, 2, 3));
            assert!(look.srgb_values);
            assert_eq!(
                p.tone_curve.as_deref(),
                Some(&[(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)][..])
            );
            assert!((p.exposure_offset - 0.25).abs() < 1e-4);
        }
    }

    #[test]
    fn refuses_files_that_are_not_profiles_or_are_damaged() {
        assert!(matches!(read_dcp(b"hello world"), Err(DcpError::NotDcp)));
        assert!(matches!(read_dcp(b""), Err(DcpError::NotDcp)));
        let good = dcp(&fields(6, 3, 1), false);
        // Cut off in the middle of the table data.
        assert!(matches!(
            read_dcp(&good[..good.len() - 40]),
            Err(DcpError::Damaged(_))
        ));
        // No name.
        let unnamed: Vec<_> = fields(6, 3, 1)
            .into_iter()
            .filter(|f| f.0 != tag::PROFILE_NAME)
            .collect();
        assert!(matches!(read_dcp(&dcp(&unnamed, false)), Err(DcpError::Unnamed)));
        // Short table data for its size.
        let mut short = fields(6, 3, 1);
        short.retain(|f| f.0 != tag::HUE_SAT_DIMS);
        short.push((tag::HUE_SAT_DIMS, Value::Long(vec![90, 30, 1])));
        assert!(matches!(read_dcp(&dcp(&short, false)), Err(DcpError::Damaged(_))));
    }

    #[test]
    fn refuses_tables_too_large_for_the_gpu_buffer() {
        let mut huge = fields(6, 3, 1);
        huge.retain(|f| f.0 != tag::HUE_SAT_DIMS);
        huge.push((tag::HUE_SAT_DIMS, Value::Long(vec![360, 100, 1])));
        assert!(matches!(read_dcp(&dcp(&huge, false)), Err(DcpError::TooLarge)));
    }

    #[test]
    fn huge_table_sizes_do_not_overflow() {
        let mut huge = fields(6, 3, 1);
        huge.retain(|f| f.0 != tag::HUE_SAT_DIMS);
        huge.push((tag::HUE_SAT_DIMS, Value::Long(vec![u32::MAX; 3])));
        assert!(matches!(read_dcp(&dcp(&huge, false)), Err(DcpError::TooLarge)));
    }

    #[test]
    fn the_second_hue_sat_map_counts_toward_the_buffer() {
        // Only the second map is present; with the 24-row look table it no
        // longer fits the GPU buffer.
        let rows = (PROFILE_MAX_ENTRIES - 10) as u32;
        let mut f = fields(rows, 1, 1);
        f.retain(|f| f.0 != tag::HUE_SAT_DATA_1);
        assert!(matches!(read_dcp(&dcp(&f, false)), Err(DcpError::TooLarge)));
    }

    #[test]
    fn tone_curve_points_are_sorted_and_cleaned() {
        let mut f = fields(6, 3, 1);
        f.retain(|f| f.0 != tag::TONE_CURVE);
        f.push((
            tag::TONE_CURVE,
            Value::Float(vec![1.0, 1.0, 0.0, 0.0, f32::NAN, 0.3, 0.5, 0.6]),
        ));
        let p = read_dcp(&dcp(&f, false)).unwrap();
        assert_eq!(
            p.tone_curve.as_deref(),
            Some(&[(0.0, 0.0), (0.5, 0.6), (1.0, 1.0)][..])
        );
    }

    #[test]
    fn a_profile_without_tables_is_still_a_profile() {
        let minimal = vec![
            (tag::PROFILE_NAME, Value::Ascii("Plain".into())),
            (tag::UNIQUE_CAMERA_MODEL, Value::Ascii("Sony ILCE-7M2".into())),
        ];
        let p = read_dcp(&dcp(&minimal, false)).unwrap();
        assert!(p.hue_sat[0].is_none() && p.look.is_none() && p.tone_curve.is_none());
        assert_eq!(p.exposure_offset, 0.0);
    }
}
