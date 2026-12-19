//! ICC color profiles embedded in exported files, so color-managed apps show the colors the
//! editor showed. A profile is built from the output space's matrix and transfer curve, as a
//! small ICC version 2 matrix/curve display profile that every reader understands.

use std::sync::OnceLock;

use crate::color::{BRADFORD_D65_TO_D50, Mat3, mul};
use crate::develop::OutputSpace;

/// The transfer curve from encoded values to linear light.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Trc {
    /// The sRGB curve (linear toe, then a 2.4 power).
    Srgb,
    /// A pure power.
    Gamma(f32),
}

/// The ICC profile of an output color space, built once per space.
pub fn icc_profile(space: OutputSpace) -> &'static [u8] {
    static PROFILES: [OnceLock<Vec<u8>>; 3] = [const { OnceLock::new() }; 3];
    let (i, name) = match space {
        OutputSpace::Srgb => (0, "sRGB IEC61966-2.1 (rawlab)"),
        OutputSpace::DisplayP3 => (1, "Display P3 (rawlab)"),
        OutputSpace::AdobeRgb => (2, "Adobe RGB (1998) compatible (rawlab)"),
    };
    let trc = space.gamma().map_or(Trc::Srgb, Trc::Gamma);
    PROFILES[i].get_or_init(|| build_profile(name, &space.to_xyz(), trc))
}

/// The ICC profile for sRGB output.
pub fn srgb_profile() -> &'static [u8] {
    icc_profile(OutputSpace::Srgb)
}

/// The CIE D50 white of the ICC profile connection space.
const D50: [f32; 3] = [0.9642, 1.0, 0.8249];

/// The display's own white, D65, stored as the media white point as version 2 display
/// profiles do (sRGB IEC61966-2.1, Adobe RGB 1998).
const D65: [f32; 3] = [0.9505, 1.0, 1.0891];

/// Entries in a sampled curve: enough that steps are far below one 16-bit code value.
const CURVE_POINTS: usize = 1024;

/// Build an ICC v2 RGB display profile from the space's linear RGB (D65) to XYZ matrix and its
/// transfer curve. The matrix is adapted to the D50 connection space with Bradford, as the
/// ICC specification asks.
fn build_profile(description: &str, to_xyz_d65: &Mat3, trc: Trc) -> Vec<u8> {
    let m = mul(&BRADFORD_D65_TO_D50, to_xyz_d65);
    let column = |c: usize| xyz_tag([m[0][c], m[1][c], m[2][c]]);
    let curve = curve_tag(trc);
    let tags: [(&[u8; 4], Vec<u8>); 9] = [
        (b"desc", desc_tag(description)),
        (b"cprt", text_tag("No copyright, use freely")),
        (b"wtpt", xyz_tag(D65)),
        (b"rXYZ", column(0)),
        (b"gXYZ", column(1)),
        (b"bXYZ", column(2)),
        (b"rTRC", curve.clone()),
        (b"gTRC", curve.clone()),
        (b"bTRC", curve),
    ];
    let table_len = 4 + tags.len() * 12;
    let mut data = Vec::new();
    let mut table = Vec::new();
    table.extend_from_slice(&(tags.len() as u32).to_be_bytes());
    // Tags with the same contents (the three curves) share one copy, as the specification
    // allows.
    let mut written: Vec<(&[u8], usize)> = Vec::new();
    for (sig, body) in &tags {
        let offset = match written.iter().find(|(b, _)| *b == body.as_slice()) {
            Some(&(_, offset)) => offset,
            None => {
                let offset = 128 + table_len + data.len();
                data.extend_from_slice(body);
                while data.len() % 4 != 0 {
                    data.push(0);
                }
                written.push((body, offset));
                offset
            }
        };
        table.extend_from_slice(*sig);
        table.extend_from_slice(&(offset as u32).to_be_bytes());
        table.extend_from_slice(&(body.len() as u32).to_be_bytes());
    }
    let size = 128 + table.len() + data.len();
    let mut out = header(size as u32);
    out.extend_from_slice(&table);
    out.extend_from_slice(&data);
    out
}

/// The 128-byte profile header.
fn header(size: u32) -> Vec<u8> {
    let mut h = vec![0u8; 128];
    h[0..4].copy_from_slice(&size.to_be_bytes());
    h[8..12].copy_from_slice(&[2, 0x10, 0, 0]); // version 2.1
    h[12..16].copy_from_slice(b"mntr");
    h[16..20].copy_from_slice(b"RGB ");
    h[20..24].copy_from_slice(b"XYZ ");
    // Creation date (fixed, so the same settings give the same file): 2026-01-01 00:00:00.
    for (i, v) in [2026u16, 1, 1, 0, 0, 0].into_iter().enumerate() {
        h[24 + i * 2..26 + i * 2].copy_from_slice(&v.to_be_bytes());
    }
    h[36..40].copy_from_slice(b"acsp");
    // Rendering intent 0 (perceptual), then the connection space illuminant.
    for (i, v) in D50.into_iter().enumerate() {
        h[68 + i * 4..72 + i * 4].copy_from_slice(&s15_fixed16(v).to_be_bytes());
    }
    h
}

fn s15_fixed16(v: f32) -> i32 {
    (v as f64 * 65536.0).round() as i32
}

fn xyz_tag(xyz: [f32; 3]) -> Vec<u8> {
    let mut t = b"XYZ \0\0\0\0".to_vec();
    for v in xyz {
        t.extend_from_slice(&s15_fixed16(v).to_be_bytes());
    }
    t
}

/// `textType`: ASCII with a terminating zero.
fn text_tag(text: &str) -> Vec<u8> {
    let mut t = b"text\0\0\0\0".to_vec();
    t.extend(text.bytes().filter(u8::is_ascii));
    t.push(0);
    t
}

/// Version 2 `textDescriptionType`: ASCII, then empty Unicode and ScriptCode parts.
fn desc_tag(text: &str) -> Vec<u8> {
    let ascii: Vec<u8> = text.bytes().filter(u8::is_ascii).chain([0]).collect();
    let mut t = b"desc\0\0\0\0".to_vec();
    t.extend_from_slice(&(ascii.len() as u32).to_be_bytes());
    t.extend_from_slice(&ascii);
    t.extend_from_slice(&[0; 4]); // Unicode language
    t.extend_from_slice(&[0; 4]); // Unicode count
    t.extend_from_slice(&[0; 2]); // ScriptCode code
    t.push(0); // ScriptCode count
    t.extend_from_slice(&[0; 67]);
    t
}

/// `curveType`: a pure power as one u8Fixed8Number, or the sRGB curve sampled at evenly
/// spaced encoded values.
fn curve_tag(trc: Trc) -> Vec<u8> {
    let mut t = b"curv\0\0\0\0".to_vec();
    match trc {
        Trc::Gamma(g) => {
            t.extend_from_slice(&1u32.to_be_bytes());
            t.extend_from_slice(&((g * 256.0).round() as u16).to_be_bytes());
        }
        Trc::Srgb => {
            t.extend_from_slice(&(CURVE_POINTS as u32).to_be_bytes());
            for i in 0..CURVE_POINTS {
                let y = crate::color::srgb_decode(i as f32 / (CURVE_POINTS - 1) as f32);
                t.extend_from_slice(&((y.clamp(0.0, 1.0) * 65535.0).round() as u16).to_be_bytes());
            }
        }
    }
    t
}
