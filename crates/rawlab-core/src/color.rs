//! Color math: matrices, white balance and color temperature.

pub type Mat3 = [[f32; 3]; 3];

pub const IDENTITY: Mat3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Linear Rec.2020 (D65) to CIE XYZ.
pub const REC2020_TO_XYZ: Mat3 = [
    [0.636_958, 0.144_616_9, 0.168_881],
    [0.262_700_2, 0.677_998_1, 0.059_301_7],
    [0.0, 0.028_072_7, 1.060_985_1],
];

/// Linear sRGB (D65) to CIE XYZ.
pub const SRGB_TO_XYZ: Mat3 = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175],
    [0.019_333_9, 0.119_192, 0.950_304_1],
];

/// Linear ProPhoto RGB (ROMM, D50) to CIE XYZ (D50).
pub const PROPHOTO_TO_XYZ_D50: Mat3 = [
    [0.797_674_9, 0.135_191_7, 0.031_353_4],
    [0.288_040_2, 0.711_874_1, 0.000_085_7],
    [0.0, 0.0, 0.825_21],
];

/// Bradford chromatic adaptation of CIE XYZ from D65 to D50.
pub const BRADFORD_D65_TO_D50: Mat3 = [
    [1.047_811_2, 0.022_886_6, -0.050_127],
    [0.029_542_4, 0.990_484_4, -0.017_049_1],
    [-0.009_234_5, 0.015_043_6, 0.752_131_6],
];

/// Luminance weights of Rec.2020 primaries.
pub const REC2020_LUMA: [f32; 3] = [0.262_700_2, 0.677_998_1, 0.059_301_7];

/// Chromaticities (x, y) of the D65 white point.
pub(crate) const D65_XY: [f32; 2] = [0.3127, 0.3290];

/// Linear RGB to CIE XYZ for a space given by the (x, y) chromaticities of its red, green and
/// blue primaries and its white point (white maps to Y = 1).
pub(crate) fn rgb_to_xyz(primaries: [[f32; 2]; 3], white: [f32; 2]) -> Mat3 {
    let xyz = |[x, y]: [f32; 2]| [x / y, 1.0, (1.0 - x - y) / y];
    let p = primaries.map(xyz);
    let cols: Mat3 = std::array::from_fn(|r| std::array::from_fn(|c| p[c][r]));
    let s = mul_vec(&invert3(&cols).expect("primaries span the plane"), xyz(white));
    std::array::from_fn(|r| std::array::from_fn(|c| cols[r][c] * s[c]))
}

pub fn mul(a: &Mat3, b: &Mat3) -> Mat3 {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

pub fn mul_vec(m: &Mat3, v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

pub fn invert3(m: &Mat3) -> Option<Mat3> {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    Some([
        [
            (e * i - f * h) * inv,
            (c * h - b * i) * inv,
            (b * f - c * e) * inv,
        ],
        [
            (f * g - d * i) * inv,
            (a * i - c * g) * inv,
            (c * d - a * f) * inv,
        ],
        [
            (d * h - e * g) * inv,
            (b * g - a * h) * inv,
            (a * e - b * d) * inv,
        ],
    ])
}

/// Linear Rec.2020 to linear sRGB.
pub fn rec2020_to_srgb() -> Mat3 {
    mul(&invert3(&SRGB_TO_XYZ).expect("invertible"), &REC2020_TO_XYZ)
}

/// Linear Rec.2020 (D65) to linear ProPhoto RGB (D50), the space camera profiles work in
/// (as DNG profiles do). Rows are normalized so neutral stays exactly neutral.
pub fn rec2020_to_prophoto() -> Mat3 {
    let to_xyz50 = mul(&BRADFORD_D65_TO_D50, &REC2020_TO_XYZ);
    let mut m = mul(&invert3(&PROPHOTO_TO_XYZ_D50).expect("invertible"), &to_xyz50);
    for row in m.iter_mut() {
        let sum: f32 = row.iter().sum();
        row.iter_mut().for_each(|v| *v /= sum);
    }
    m
}

/// White-balanced camera RGB to linear Rec.2020.
///
/// Rows of `xyz_to_cam * rec2020_to_xyz` are normalized so a white-balanced neutral
/// (1, 1, 1) in camera space maps to (1, 1, 1) in Rec.2020, as dcraw and LibRaw do.
pub fn cam_to_rec2020(xyz_to_cam: &Mat3) -> Mat3 {
    let mut rgb_to_cam = mul(xyz_to_cam, &REC2020_TO_XYZ);
    for row in rgb_to_cam.iter_mut() {
        let sum: f32 = row.iter().sum();
        if sum.abs() > 1e-9 {
            row.iter_mut().for_each(|v| *v /= sum);
        }
    }
    invert3(&rgb_to_cam).unwrap_or(IDENTITY)
}

/// CIE xy chromaticity of a Planckian (blackbody) light, Kim et al. cubic approximation.
/// Valid for 1667 K to 25000 K; inputs outside are clamped.
pub fn cct_to_xy(kelvin: f32) -> (f32, f32) {
    let t = kelvin.clamp(1667.0, 25000.0) as f64;
    let (t2, t3) = (t * t, t * t * t);
    let x = if t <= 4000.0 {
        -0.266_123_9e9 / t3 - 0.234_358_9e6 / t2 + 0.877_695_6e3 / t + 0.179_910
    } else {
        -3.025_846_9e9 / t3 + 2.107_037_9e6 / t2 + 0.222_634_7e3 / t + 0.240_390
    };
    let (x2, x3) = (x * x, x * x * x);
    let y = if t <= 2222.0 {
        -1.106_381_4 * x3 - 1.348_110_20 * x2 + 2.185_558_32 * x - 0.202_196_83
    } else if t <= 4000.0 {
        -0.954_947_6 * x3 - 1.374_185_93 * x2 + 2.091_370_15 * x - 0.167_488_67
    } else {
        3.081_758_0 * x3 - 5.873_386_70 * x2 + 3.751_129_97 * x - 0.370_014_83
    };
    (x as f32, y as f32)
}

/// XYZ (Y = 1) of a blackbody light at `kelvin`.
pub fn cct_to_xyz(kelvin: f32) -> [f32; 3] {
    let (x, y) = cct_to_xy(kelvin);
    [x / y, 1.0, (1.0 - x - y) / y]
}

/// Camera multipliers (red, green, blue; green = 1) that make light of color `white_xyz` neutral.
pub fn multipliers_for_white(xyz_to_cam: &Mat3, white_xyz: [f32; 3]) -> [f32; 3] {
    let cam = mul_vec(xyz_to_cam, white_xyz);
    if cam.iter().any(|c| *c <= 1e-9) {
        return [1.0, 1.0, 1.0];
    }
    [cam[1] / cam[0], 1.0, cam[1] / cam[2]]
}

/// Tint scale for the green multiplier. Positive tint adds magenta (less green).
fn tint_green_factor(tint: f32) -> f32 {
    (-tint / 150.0 * 0.35_f32).exp2()
}

/// Camera multipliers for a temperature (Kelvin) and tint (-150..+150), green = 1.
pub fn multipliers_for_temp_tint(xyz_to_cam: &Mat3, kelvin: f32, tint: f32) -> [f32; 3] {
    let m = multipliers_for_white(xyz_to_cam, cct_to_xyz(kelvin));
    let g = tint_green_factor(tint);
    // Normalize back to green = 1 so only the ratio changes.
    [m[0] / g, 1.0, m[2] / g]
}

/// Estimate the temperature and tint that reproduce as-shot camera multipliers.
pub fn temp_tint_from_multipliers(xyz_to_cam: &Mat3, mult: [f32; 3]) -> (f32, f32) {
    // Red/blue balance depends mostly on temperature: search it in mired space.
    let target = (mult[0] / mult[2]).ln();
    let err = |k: f32| {
        let m = multipliers_for_white(xyz_to_cam, cct_to_xyz(k));
        (m[0] / m[2]).ln() - target
    };
    let (mut lo, mut hi) = (1.0e6 / 25000.0, 1.0e6 / 2000.0); // mireds
    let increasing = err(1.0e6 / lo) < err(1.0e6 / hi);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        let e = err(1.0e6 / mid);
        if (e < 0.0) != increasing {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let kelvin = 1.0e6 / (0.5 * (lo + hi));
    // Tint from what is left in the green channel.
    let m = multipliers_for_white(xyz_to_cam, cct_to_xyz(kelvin));
    let g = (m[0] * m[2] / (mult[0] * mult[2])).sqrt(); // green factor relative to the locus
    let tint = if g > 0.0 { -g.log2() / 0.35 * 150.0 } else { 0.0 };
    (kelvin, tint.clamp(-150.0, 150.0))
}

/// sRGB transfer function (linear 0..1 to encoded 0..1).
pub fn srgb_encode(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// Inverse of [`srgb_encode`] (encoded 0..1 to linear 0..1).
pub fn srgb_decode(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.040_45 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear sRGB to Oklab's LMS cone space (Björn Ottosson, 2020).
pub const SRGB_TO_OKLAB_LMS: Mat3 = [
    [0.412_221_46, 0.536_332_55, 0.051_445_995],
    [0.211_903_5, 0.680_699_5, 0.107_396_96],
    [0.088_302_46, 0.281_718_85, 0.629_978_7],
];

/// Cube-rooted LMS to Oklab (L, a, b).
pub const OKLAB_LMS_TO_LAB: Mat3 = [
    [0.210_454_26, 0.793_617_8, -0.004_072_047],
    [1.977_998_5, -2.428_592_2, 0.450_593_7],
    [0.025_904_037, 0.782_771_77, -0.808_675_77],
];

/// Oklab (L, a, b) to cube-rooted LMS.
pub const OKLAB_LAB_TO_LMS: Mat3 = [
    [1.0, 0.396_337_78, 0.215_803_76],
    [1.0, -0.105_561_346, -0.063_854_17],
    [1.0, -0.089_484_18, -1.291_485_5],
];

/// LMS to linear sRGB.
pub const OKLAB_LMS_TO_SRGB: Mat3 = [
    [4.076_741_7, -3.307_711_6, 0.230_969_94],
    [-1.268_438, 2.609_757_4, -0.341_319_38],
    [-0.004_196_086_3, -0.703_418_6, 1.707_614_7],
];

/// Linear sRGB to Oklab. Works for out-of-gamut (negative) values too.
pub fn srgb_to_oklab(rgb: [f32; 3]) -> [f32; 3] {
    let lms = mul_vec(&SRGB_TO_OKLAB_LMS, rgb).map(f32::cbrt);
    mul_vec(&OKLAB_LMS_TO_LAB, lms)
}

/// Oklab to linear sRGB (not clamped).
pub fn oklab_to_srgb(lab: [f32; 3]) -> [f32; 3] {
    let lms = mul_vec(&OKLAB_LAB_TO_LMS, lab).map(|v| v * v * v);
    mul_vec(&OKLAB_LMS_TO_SRGB, lms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_to_xyz_from_primaries_matches_srgb() {
        let m = rgb_to_xyz([[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]], D65_XY);
        for r in 0..3 {
            for c in 0..3 {
                assert!((m[r][c] - SRGB_TO_XYZ[r][c]).abs() < 1e-3, "{m:?}");
            }
        }
    }

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// An approximate Sony A7 II matrix (XYZ to camera), in the usual dcraw form.
    const A7II: Mat3 = [
        [0.5271, -0.0712, -0.0347],
        [-0.6153, 1.3653, 0.2763],
        [-0.1601, 0.2366, 0.7242],
    ];

    #[test]
    fn inverse_roundtrip() {
        let inv = invert3(&A7II).unwrap();
        let id = mul(&A7II, &inv);
        for (i, row) in id.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                assert!(close(*v, if i == j { 1.0 } else { 0.0 }, 1e-4), "{id:?}");
            }
        }
    }

    #[test]
    fn neutral_maps_to_neutral() {
        let m = cam_to_rec2020(&A7II);
        let out = mul_vec(&m, [1.0, 1.0, 1.0]);
        for c in out {
            assert!(close(c, 1.0, 1e-4), "{out:?}");
        }
    }

    #[test]
    fn planckian_6500k() {
        // The blackbody at 6500 K sits just below D65 (0.3127, 0.3290) on the locus.
        let (x, y) = cct_to_xy(6500.0);
        assert!(close(x, 0.3135, 0.002) && close(y, 0.3237, 0.002), "{x} {y}");
    }

    #[test]
    fn warmer_light_needs_more_blue_gain() {
        let tungsten = multipliers_for_white(&A7II, cct_to_xyz(3000.0));
        let daylight = multipliers_for_white(&A7II, cct_to_xyz(5500.0));
        assert!(tungsten[2] > daylight[2]);
        assert!(tungsten[0] < daylight[0]);
    }

    #[test]
    fn temperature_roundtrip() {
        for k in [2800.0, 4000.0, 5500.0, 7500.0] {
            for tint in [-30.0, 0.0, 25.0] {
                let m = multipliers_for_temp_tint(&A7II, k, tint);
                let (k2, t2) = temp_tint_from_multipliers(&A7II, m);
                assert!((k2 - k).abs() / k < 0.01, "{k} -> {k2}");
                assert!(close(t2, tint, 1.0), "{tint} -> {t2}");
            }
        }
    }

    #[test]
    fn srgb_endpoints() {
        assert_eq!(srgb_encode(0.0), 0.0);
        assert!(close(srgb_encode(1.0), 1.0, 1e-6));
        assert!(close(srgb_encode(0.18), 0.4614, 1e-3));
    }

    #[test]
    fn oklab_roundtrip_and_reference_values() {
        for rgb in [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [0.2, 0.5, 0.8],
            [1.0, 0.0, 0.0],
            [-0.05, 0.3, 1.1],
        ] {
            let back = oklab_to_srgb(srgb_to_oklab(rgb));
            for c in 0..3 {
                assert!(close(back[c], rgb[c], 1e-4), "{rgb:?} -> {back:?}");
            }
        }
        // White is L=1 with no chroma; pure sRGB red has hue about 29 degrees (published values).
        let w = srgb_to_oklab([1.0; 3]);
        assert!(
            close(w[0], 1.0, 1e-3) && close(w[1], 0.0, 1e-3) && close(w[2], 0.0, 1e-3),
            "{w:?}"
        );
        let r = srgb_to_oklab([1.0, 0.0, 0.0]);
        assert!(close(r[0], 0.628, 2e-3), "{r:?}");
        assert!(close(r[2].atan2(r[1]).to_degrees(), 29.2, 0.5), "{r:?}");
    }
}
