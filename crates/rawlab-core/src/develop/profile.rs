//! Camera color profiles: a hue, saturation and value lookup table (as in a DNG profile's
//! HueSatMap) applied in linear ProPhoto RGB before exposure, an optional look table after
//! exposure, and a base tone curve applied to luminance after the Tone sliders. A DCP
//! profile can also replace the camera matrix with its forward matrix. The camera matrix alone
//! gives accurate but flat color; a profile adds the starting look.

use std::sync::{Arc, OnceLock};

use crate::camera_profile::Dcp;
use crate::color::{self, Mat3};
use crate::curve::LUT_SIZE;
use crate::decode::RawFrame;
use crate::recipe::Profile;

use super::tone::TONE_GAMMA;

/// Most table entries a profile may have; the GPU keeps room for this many.
pub const PROFILE_MAX_ENTRIES: usize = 16_384;

/// A hue, saturation and value lookup table. For each grid point: hue shift (degrees),
/// saturation scale and value scale. Entries are ordered value, then hue, then saturation
/// (the DNG order). Hue wraps; saturation and value run 0..1 and clamp.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileTable {
    pub hue_divs: u32,
    pub sat_divs: u32,
    pub val_divs: u32,
    /// The value axis is indexed by sRGB-encoded value instead of linear value.
    pub srgb_values: bool,
    pub entries: Vec<[f32; 3]>,
}

/// Base tone curve: output for 256 evenly spaced inputs over 0..1 of perceptual luminance
/// (the Tone sliders' space).
pub type BaseCurve = [f32; LUT_SIZE];

/// A profile resolved for the pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileParams {
    /// Lookup table applied before exposure.
    pub table: Option<Arc<ProfileTable>>,
    /// Look table applied after exposure.
    pub look: Option<Arc<ProfileTable>>,
    pub base_curve: Option<Arc<BaseCurve>>,
    /// Working Rec.2020 to the profile's linear ProPhoto, and back.
    pub to_profile: Mat3,
    pub from_profile: Mat3,
    /// White-balanced camera RGB to Rec.2020 from the profile's forward matrix, replacing the
    /// camera matrix.
    pub cam_to_rgb: Option<Mat3>,
    /// Exposure the profile adds, in stops.
    pub exposure_offset: f32,
}

impl ProfileParams {
    /// Resolve `profile` for `frame` under white balance `temperature` (kelvin), which blends
    /// a DCP's two calibrations. A DCP that is not attached to the frame renders as Standard.
    pub fn resolve(profile: &Profile, frame: &RawFrame, temperature: f32) -> Self {
        let to_profile = color::rec2020_to_prophoto();
        let from_profile = color::invert3(&to_profile).expect("invertible");
        let none = Self {
            table: None,
            look: None,
            base_curve: None,
            to_profile,
            from_profile,
            cam_to_rgb: None,
            exposure_offset: 0.0,
        };
        let standard = || {
            let s = standard();
            Self {
                table: Some(s.0.clone()),
                base_curve: Some(s.1.clone()),
                ..none.clone()
            }
        };
        match profile {
            Profile::CameraMatrix => none,
            Profile::Standard => standard(),
            Profile::Dcp { name } => match find_dcp(frame, name) {
                Some(dcp) => from_dcp(dcp, temperature, none),
                None => standard(),
            },
        }
    }
}

/// The DCP of that name attached to `frame`, if any.
pub fn find_dcp<'a>(frame: &'a RawFrame, name: &str) -> Option<&'a Dcp> {
    frame
        .camera_profiles
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.as_ref())
}

fn from_dcp(dcp: &Dcp, temperature: f32, base: ProfileParams) -> ProfileParams {
    let g = calibration_weight(dcp.illuminants, temperature);
    let table = match &dcp.hue_sat {
        [Some(a), Some(b)] => Some(blend_tables(a, b, g)),
        [Some(a), None] | [None, Some(a)] => Some(a.clone()),
        [None, None] => None,
    };
    let forward = match dcp.forward {
        [Some(a), Some(b)] => Some(std::array::from_fn(|r| {
            std::array::from_fn(|c| b[r][c] + (a[r][c] - b[r][c]) * g)
        })),
        [Some(a), None] | [None, Some(a)] => Some(a),
        [None, None] => None,
    };
    ProfileParams {
        table,
        look: dcp.look.clone(),
        base_curve: dcp
            .tone_curve
            .as_deref()
            .map(|pts| Arc::new(base_curve_from_points(pts))),
        cam_to_rgb: forward.map(|fm| forward_to_rec2020(&fm)),
        exposure_offset: dcp.exposure_offset,
        ..base
    }
}

/// Color temperature (kelvin) of an EXIF light source code, or 0 when it has none.
fn illuminant_kelvin(code: u16) -> f32 {
    match code {
        1 | 4 | 9 => 5500.0,
        2 | 14 => 4150.0,
        3 => 2850.0,
        10 => 6500.0,
        11 => 7500.0,
        12 => 6430.0,
        13 => 5000.0,
        15 => 3450.0,
        16 => 2940.0,
        17 => 2856.0,
        18 => 4874.0,
        19 => 6774.0,
        20 => 5503.0,
        21 => 6504.0,
        22 => 7504.0,
        23 => 5003.0,
        24 => 3200.0,
        _ => 0.0,
    }
}

/// Weight of calibration 1 (0..1) at `temperature`, linear in inverse temperature between the
/// two calibrations, as the DNG specification does.
pub fn calibration_weight(illuminants: [u16; 2], temperature: f32) -> f32 {
    let (t1, t2) = (
        illuminant_kelvin(illuminants[0]),
        illuminant_kelvin(illuminants[1]),
    );
    if t1 <= 0.0 || t2 <= 0.0 || t1 == t2 || !temperature.is_finite() || temperature <= 0.0 {
        return 1.0;
    }
    let w = (1.0 / temperature - 1.0 / t2) / (1.0 / t1 - 1.0 / t2);
    w.clamp(0.0, 1.0)
}

/// `a * g + b * (1 - g)`, entry by entry; `a` alone when the sizes differ.
fn blend_tables(a: &Arc<ProfileTable>, b: &Arc<ProfileTable>, g: f32) -> Arc<ProfileTable> {
    let same = (a.hue_divs, a.sat_divs, a.val_divs) == (b.hue_divs, b.sat_divs, b.val_divs);
    if !same || g >= 1.0 {
        return a.clone();
    }
    if g <= 0.0 {
        return b.clone();
    }
    Arc::new(ProfileTable {
        entries: a
            .entries
            .iter()
            .zip(&b.entries)
            .map(|(x, y)| std::array::from_fn(|c| y[c] + (x[c] - y[c]) * g))
            .collect(),
        ..(**a).clone()
    })
}

/// A DCP forward matrix (balanced camera to XYZ D50) as balanced camera to Rec.2020 (D65),
/// rows normalized so a balanced neutral stays exactly neutral.
fn forward_to_rec2020(fm: &Mat3) -> Mat3 {
    let xyz50_to_xyz65 = color::invert3(&color::BRADFORD_D65_TO_D50).expect("invertible");
    let xyz_to_rec2020 = color::invert3(&color::REC2020_TO_XYZ).expect("invertible");
    let mut m = color::mul(&xyz_to_rec2020, &color::mul(&xyz50_to_xyz65, fm));
    for row in m.iter_mut() {
        let sum: f32 = row.iter().sum();
        if sum.abs() > 1e-6 {
            row.iter_mut().for_each(|v| *v /= sum);
        }
    }
    m
}

/// A tone curve on linear values (DCP points) as a base curve on perceptual luminance.
fn base_curve_from_points(points: &[(f32, f32)]) -> BaseCurve {
    let curve = |x: f32| -> f32 {
        let i = points.partition_point(|p| p.0 < x);
        if i == 0 {
            return points[0].1;
        }
        if i >= points.len() {
            return points[points.len() - 1].1;
        }
        let (a, b) = (points[i - 1], points[i]);
        let span = b.0 - a.0;
        if span <= 0.0 {
            return b.1;
        }
        a.1 + (b.1 - a.1) * (x - a.0) / span
    };
    std::array::from_fn(|i| {
        let v = i as f32 / (LUT_SIZE - 1) as f32;
        curve(v.powf(TONE_GAMMA)).max(0.0).powf(1.0 / TONE_GAMMA)
    })
}

/// Apply the profile's lookup table to a linear Rec.2020 pixel (before exposure).
pub fn apply_profile_table(rgb: [f32; 3], p: &ProfileParams) -> [f32; 3] {
    apply_in_prophoto(rgb, p.table.as_deref(), p)
}

/// Apply the profile's look table to a linear Rec.2020 pixel (after exposure).
pub fn apply_profile_look(rgb: [f32; 3], p: &ProfileParams) -> [f32; 3] {
    apply_in_prophoto(rgb, p.look.as_deref(), p)
}

fn apply_in_prophoto(rgb: [f32; 3], table: Option<&ProfileTable>, p: &ProfileParams) -> [f32; 3] {
    let Some(t) = table else { return rgb };
    let pro = color::mul_vec(&p.to_profile, rgb);
    let mapped = apply_table(pro, t);
    color::mul_vec(&p.from_profile, mapped).map(|c| c.max(0.0))
}

/// Apply the base tone curve to perceptual luminance `v` (identity slope outside 0..1).
pub fn apply_base_curve(v: f32, p: &ProfileParams) -> f32 {
    let Some(c) = &p.base_curve else { return v };
    if v <= 0.0 {
        return c[0] + v;
    }
    if v >= 1.0 {
        return c[LUT_SIZE - 1] + (v - 1.0);
    }
    let f = v * (LUT_SIZE - 1) as f32;
    let i = (f as usize).min(LUT_SIZE - 2);
    let t = f - i as f32;
    c[i] + (c[i + 1] - c[i]) * t
}

/// RGB to hue (0..6), saturation and value, as the DNG reference code does.
pub fn rgb_to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let range = max - min;
    if max <= 0.0 || range <= 0.0 {
        return [0.0, 0.0, max.max(0.0)];
    }
    let h = if r == max {
        let h = (g - b) / range;
        if h < 0.0 { h + 6.0 } else { h }
    } else if g == max {
        2.0 + (b - r) / range
    } else {
        4.0 + (r - g) / range
    };
    [h, range / max, max]
}

/// Hue (0..6), saturation and value back to RGB.
pub fn hsv_to_rgb([h, s, v]: [f32; 3]) -> [f32; 3] {
    if s <= 0.0 {
        return [v; 3];
    }
    let i = (h.floor() as i32).clamp(0, 5);
    let f = h - i as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match i {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// Look up and apply `t` to one linear ProPhoto pixel.
fn apply_table(rgb: [f32; 3], t: &ProfileTable) -> [f32; 3] {
    let [h, s, v] = rgb_to_hsv(rgb);
    let [shift, sat_scale, val_scale] = lookup(t, h, s, v);
    let mut h = h + shift * (6.0 / 360.0);
    if h < 0.0 {
        h += 6.0;
    }
    if h >= 6.0 {
        h -= 6.0;
    }
    hsv_to_rgb([h, (s * sat_scale).clamp(0.0, 1.0), v * val_scale])
}

/// Trilinear lookup: hue wraps, saturation and value clamp.
fn lookup(t: &ProfileTable, h: f32, s: f32, v: f32) -> [f32; 3] {
    let (hd, sd, vd) = (t.hue_divs as usize, t.sat_divs as usize, t.val_divs as usize);
    let hf = h * hd as f32 / 6.0;
    let h0 = (hf.floor() as usize).min(hd - 1);
    let h1 = (h0 + 1) % hd;
    let th = (hf - h0 as f32).clamp(0.0, 1.0);
    let axis = |x: f32, n: usize| -> (usize, usize, f32) {
        if n < 2 {
            return (0, 0, 0.0);
        }
        let f = x.clamp(0.0, 1.0) * (n - 1) as f32;
        let i = (f as usize).min(n - 2);
        (i, i + 1, f - i as f32)
    };
    let (s0, s1, ts) = axis(s, sd);
    let v = if t.srgb_values {
        color::srgb_encode(v.clamp(0.0, 1.0))
    } else {
        v
    };
    let (v0, v1, tv) = axis(v, vd);
    let at = |vi: usize, hi: usize, si: usize| t.entries[(vi * hd + hi) * sd + si];
    let lerp = |a: [f32; 3], b: [f32; 3], k: f32| std::array::from_fn(|c| a[c] + (b[c] - a[c]) * k);
    let plane = |vi: usize| {
        let lo = lerp(at(vi, h0, s0), at(vi, h0, s1), ts);
        let hi = lerp(at(vi, h1, s0), at(vi, h1, s1), ts);
        lerp(lo, hi, th)
    };
    lerp(plane(v0), plane(v1), tv)
}

/// Hue grid of the built-in Standard profile (10 degree steps) and its saturation steps.
const STANDARD_HUE_DIVS: u32 = 36;
const STANDARD_SAT_DIVS: u32 = 8;
/// Saturation added to mid-saturated colors, before the taper toward full saturation.
const STANDARD_SAT_BOOST: f32 = 0.12;
/// Extra saturation and darkening for blues (skies), and less boost on skin tones.
const STANDARD_BLUE_BOOST: f32 = 0.08;
const STANDARD_BLUE_DARKEN: f32 = 0.05;
const STANDARD_SKIN_EASE: f32 = 0.07;
/// ProPhoto HSV hues (degrees) of sky blue and of skin, and the width of their bells.
const STANDARD_BLUE_HUE: f32 = 215.0;
const STANDARD_SKIN_HUE: f32 = 25.0;
const STANDARD_HUE_WIDTH: f32 = 35.0;
/// Slope of the base curve at middle gray is 1 + this (and 1 - this at the ends).
const STANDARD_CONTRAST: f32 = 0.2;

/// The built-in Standard profile, built once.
fn standard() -> &'static (Arc<ProfileTable>, Arc<BaseCurve>) {
    static STANDARD: OnceLock<(Arc<ProfileTable>, Arc<BaseCurve>)> = OnceLock::new();
    STANDARD.get_or_init(|| (Arc::new(standard_table()), Arc::new(standard_curve())))
}

fn hue_bell(deg: f32, centre: f32) -> f32 {
    let d = ((deg - centre + 540.0) % 360.0) - 180.0;
    (-(d / STANDARD_HUE_WIDTH).powi(2)).exp()
}

fn standard_table() -> ProfileTable {
    let (hd, sd) = (STANDARD_HUE_DIVS, STANDARD_SAT_DIVS);
    let mut entries = Vec::with_capacity((hd * sd) as usize);
    for hi in 0..hd {
        let deg = hi as f32 * 360.0 / hd as f32;
        let blue = hue_bell(deg, STANDARD_BLUE_HUE);
        let skin = hue_bell(deg, STANDARD_SKIN_HUE);
        let boost = STANDARD_SAT_BOOST + STANDARD_BLUE_BOOST * blue - STANDARD_SKIN_EASE * skin;
        for si in 0..sd {
            let s = si as f32 / (sd - 1) as f32;
            // No change at full saturation, so saturated colors do not clip.
            let taper = 1.0 - s * s;
            entries.push([0.0, 1.0 + boost * taper, 1.0 - STANDARD_BLUE_DARKEN * blue * s]);
        }
    }
    ProfileTable {
        hue_divs: hd,
        sat_divs: sd,
        val_divs: 1,
        srgb_values: false,
        entries,
    }
}

fn standard_curve() -> BaseCurve {
    std::array::from_fn(|i| {
        let v = i as f32 / (LUT_SIZE - 1) as f32;
        let tau = std::f32::consts::TAU;
        v - STANDARD_CONTRAST * (tau * v).sin() / tau
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(p: &Profile) -> ProfileParams {
        ProfileParams::resolve(p, &crate::synthetic::flat_frame(2, 2, [0.2; 3]), 5500.0)
    }

    fn standard_params() -> ProfileParams {
        resolve(&Profile::Standard)
    }

    #[test]
    fn hsv_round_trips() {
        for rgb in [
            [0.2, 0.5, 0.9],
            [0.9, 0.1, 0.3],
            [0.4, 0.4, 0.1],
            [0.3, 0.3, 0.3],
            [0.0, 0.0, 0.0],
            [1.5, 0.2, 0.7],
        ] {
            let back = hsv_to_rgb(rgb_to_hsv(rgb));
            for c in 0..3 {
                assert!((back[c] - rgb[c]).abs() < 1e-5, "{rgb:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn an_identity_table_changes_nothing() {
        let t = ProfileTable {
            hue_divs: 6,
            sat_divs: 3,
            val_divs: 2,
            srgb_values: false,
            entries: vec![[0.0, 1.0, 1.0]; 36],
        };
        let p = ProfileParams {
            table: Some(Arc::new(t)),
            ..resolve(&Profile::CameraMatrix)
        };
        for rgb in [[0.2, 0.5, 0.9], [0.9, 0.1, 0.3], [0.18; 3]] {
            let out = apply_profile_table(rgb, &p);
            for c in 0..3 {
                assert!((out[c] - rgb[c]).abs() < 1e-5, "{rgb:?} -> {out:?}");
            }
        }
    }

    #[test]
    fn a_hue_shift_rotates_hue_and_wraps() {
        // +60 degrees everywhere: red (hue 0) becomes yellow (hue 1); magenta wraps to red.
        let t = ProfileTable {
            hue_divs: 4,
            sat_divs: 2,
            val_divs: 1,
            srgb_values: false,
            entries: vec![[60.0, 1.0, 1.0]; 8],
        };
        let red = apply_table([0.8, 0.0, 0.0], &t);
        assert!((red[0] - 0.8).abs() < 1e-5 && (red[1] - 0.8).abs() < 1e-5 && red[2].abs() < 1e-5);
        let magenta = apply_table([0.8, 0.0, 0.8], &t);
        assert!((magenta[0] - 0.8).abs() < 1e-5 && magenta[1].abs() < 1e-5 && magenta[2].abs() < 1e-5);
    }

    #[test]
    fn camera_matrix_has_no_profile_stage() {
        let p = resolve(&Profile::CameraMatrix);
        assert!(p.table.is_none() && p.base_curve.is_none());
        assert_eq!(apply_profile_table([0.2, 0.5, 0.9], &p), [0.2, 0.5, 0.9]);
        assert_eq!(apply_base_curve(0.3, &p), 0.3);
    }

    #[test]
    fn standard_keeps_neutrals_neutral_and_saturates_color() {
        let p = standard_params();
        for g in [0.02, 0.18, 0.7, 1.4] {
            let out = apply_profile_table([g; 3], &p);
            for c in out {
                assert!((c - g).abs() < 1e-4 * g.max(1.0), "{g} -> {out:?}");
            }
        }
        let sat = |rgb: [f32; 3]| rgb_to_hsv(color::mul_vec(&p.to_profile, rgb))[1];
        let muted = [0.15, 0.25, 0.15];
        assert!(sat(apply_profile_table(muted, &p)) > sat(muted) * 1.05);
    }

    #[test]
    fn standard_leaves_fully_saturated_colors_alone() {
        let p = standard_params();
        let t = p.table.as_ref().unwrap();
        for hi in 0..t.hue_divs as usize {
            let last = t.entries[hi * t.sat_divs as usize + t.sat_divs as usize - 1];
            assert!((last[1] - 1.0).abs() < 1e-6, "{last:?}");
        }
    }

    #[test]
    fn standard_eases_skin_and_deepens_sky() {
        let t = standard_table();
        let sat_boost = |deg: f32| {
            let hi = (deg / 10.0) as usize;
            t.entries[hi * t.sat_divs as usize + 3][1]
        };
        assert!(sat_boost(STANDARD_SKIN_HUE - 5.0) < sat_boost(120.0));
        assert!(sat_boost(STANDARD_BLUE_HUE - 5.0) > sat_boost(120.0));
    }

    #[test]
    fn standard_base_curve_adds_midtone_contrast_and_keeps_the_ends() {
        let p = standard_params();
        let at = |v: f32| apply_base_curve(v, &p);
        assert!(at(0.0).abs() < 1e-6);
        assert!((at(1.0) - 1.0).abs() < 1e-6);
        assert!((at(0.5) - 0.5).abs() < 1e-3);
        assert!(at(0.3) < 0.3 && at(0.7) > 0.7);
        assert!((at(1.2) - 1.2).abs() < 1e-5, "identity slope above white");
        let slope = (at(0.51) - at(0.49)) / 0.02;
        assert!((slope - (1.0 + STANDARD_CONTRAST)).abs() < 0.02, "{slope}");
    }

    #[test]
    fn prophoto_matrix_keeps_white_and_matches_the_standard_primaries() {
        let m = color::rec2020_to_prophoto();
        let w = color::mul_vec(&m, [1.0; 3]);
        for c in w {
            assert!((c - 1.0).abs() < 1e-5, "{w:?}");
        }
        // Rec.2020 green is inside ProPhoto, so it maps to a positive mix.
        let g = color::mul_vec(&m, [0.0, 1.0, 0.0]);
        assert!(g.iter().all(|&c| c >= -1e-3), "{g:?}");
    }

    fn sample_dcp() -> Dcp {
        let table = |shift: f32| {
            Arc::new(ProfileTable {
                hue_divs: 6,
                sat_divs: 2,
                val_divs: 1,
                srgb_values: false,
                entries: vec![[shift, 1.2, 1.0]; 12],
            })
        };
        Dcp {
            name: "Camera Vivid".into(),
            camera: "Synthetic 2x2".into(),
            illuminants: [17, 21],
            forward: [Some(color::PROPHOTO_TO_XYZ_D50), Some(color::PROPHOTO_TO_XYZ_D50)],
            hue_sat: [Some(table(10.0)), Some(table(-10.0))],
            look: Some(table(0.0)),
            tone_curve: Some(vec![(0.0, 0.0), (0.18, 0.25), (1.0, 1.0)]),
            exposure_offset: 0.5,
        }
    }

    fn frame_with(dcp: Dcp) -> RawFrame {
        let mut f = crate::synthetic::flat_frame(2, 2, [0.2; 3]);
        f.camera_profiles = vec![Arc::new(dcp)];
        f
    }

    #[test]
    fn calibrations_blend_by_inverse_temperature() {
        let ill = [17, 21];
        assert_eq!(calibration_weight(ill, 2000.0), 1.0);
        assert_eq!(calibration_weight(ill, 2856.0), 1.0);
        assert_eq!(calibration_weight(ill, 9000.0), 0.0);
        let mid = 2.0 / (1.0 / 2856.0 + 1.0 / 6504.0);
        assert!((calibration_weight(ill, mid) - 0.5).abs() < 1e-4);
        // Unknown or equal illuminants use calibration 1.
        assert_eq!(calibration_weight([0, 21], 4000.0), 1.0);
        assert_eq!(calibration_weight([21, 21], 4000.0), 1.0);
    }

    #[test]
    fn a_dcp_brings_its_tables_curve_matrix_and_exposure() {
        let frame = frame_with(sample_dcp());
        let dcp = Profile::Dcp {
            name: "Camera Vivid".into(),
        };
        let warm = ProfileParams::resolve(&dcp, &frame, 2856.0);
        let cool = ProfileParams::resolve(&dcp, &frame, 6504.0);
        assert_eq!(warm.table.as_ref().unwrap().entries[0][0], 10.0);
        assert_eq!(cool.table.as_ref().unwrap().entries[0][0], -10.0);
        let mid = ProfileParams::resolve(&dcp, &frame, 2.0 / (1.0 / 2856.0 + 1.0 / 6504.0));
        assert!(mid.table.as_ref().unwrap().entries[0][0].abs() < 1e-3);
        assert!(warm.look.is_some());
        assert_eq!(warm.exposure_offset, 0.5);
        // The forward matrix keeps a balanced neutral neutral.
        let m = warm.cam_to_rgb.unwrap();
        for c in color::mul_vec(&m, [1.0; 3]) {
            assert!((c - 1.0).abs() < 1e-5);
        }
        // The tone curve lifts middle grey (0.18 -> 0.25 linear).
        let v = 0.18f32.powf(1.0 / TONE_GAMMA);
        let out = apply_base_curve(v, &warm).powf(TONE_GAMMA);
        assert!((out - 0.25).abs() < 0.01, "{out}");
        // DevelopParams picks them up.
        let r = crate::recipe::EditRecipe {
            profile: dcp,
            exposure: 1.0,
            ..Default::default()
        };
        let p = super::super::params::DevelopParams::resolve(&frame, &r);
        assert!((p.exposure_gain - 1.5f32.exp2()).abs() < 1e-4);
        assert!(p.profile.look.is_some());
    }

    #[test]
    fn a_missing_dcp_renders_as_standard() {
        let frame = frame_with(sample_dcp());
        let gone = ProfileParams::resolve(
            &Profile::Dcp {
                name: "Deleted".into(),
            },
            &frame,
            5000.0,
        );
        assert_eq!(gone, standard_params());
        assert!(find_dcp(&frame, "Deleted").is_none());
        assert!(find_dcp(&frame, "Camera Vivid").is_some());
    }

    #[test]
    fn srgb_value_encoding_indexes_the_value_axis_by_encoded_value() {
        let table = |srgb_values| ProfileTable {
            hue_divs: 1,
            sat_divs: 2,
            val_divs: 2,
            srgb_values,
            // Value plane 0 keeps value, plane 1 halves it.
            entries: vec![[0.0, 1.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.5], [0.0, 1.0, 0.5]],
        };
        let px = [0.18, 0.1, 0.05];
        let lin = apply_table(px, &table(false));
        let enc = apply_table(px, &table(true));
        // 0.18 sits at 0.18 of the linear axis but at about 0.46 of the encoded one.
        assert!((lin[0] / px[0] - (1.0 - 0.5 * 0.18)).abs() < 1e-3, "{lin:?}");
        assert!(
            (enc[0] / px[0] - (1.0 - 0.5 * color::srgb_encode(0.18))).abs() < 1e-3,
            "{enc:?}"
        );
    }

    #[test]
    fn a_linear_identity_tone_curve_is_an_identity_base_curve() {
        let c = base_curve_from_points(&[(0.0, 0.0), (1.0, 1.0)]);
        for (i, v) in c.iter().enumerate() {
            let x = i as f32 / (LUT_SIZE - 1) as f32;
            assert!((v - x).abs() < 1e-4, "{i}: {v}");
        }
    }
}
