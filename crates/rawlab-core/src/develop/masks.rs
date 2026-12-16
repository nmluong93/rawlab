//! Local adjustments, CPU reference: how much each mask covers a point of the upright photo,
//! and what the summed mask settings do to a pixel. `develop.wgsl` has the same functions
//! (`mask_weight`, `apply_masks`); the GPU reads [`MaskParams::rows`] and [`MaskParams::dabs`].

use crate::color::REC2020_LUMA;
use crate::recipe::{Dab, LocalAmounts, Mask, MaskShape};

use super::smoothstep;

/// Smallest feather used, so a hard edge never divides by zero.
const MIN_FEATHER: f32 = 1e-3;
/// Mid grey that mask contrast pivots around (linear).
const MID_GREY: f32 = 0.18;

/// Mask shape kinds as the shader numbers them.
const KIND_LINEAR: f32 = 0.0;
const KIND_RADIAL: f32 = 1.0;
const KIND_BRUSH: f32 = 2.0;

/// The masks resolved for the pipeline: four rows per mask (the shader's layout) and every
/// brush dab as two rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MaskParams {
    /// Width over height of the upright photo.
    pub aspect: f32,
    /// Per mask: shape A, shape B (kind, angle in radians, feather, invert), amounts A
    /// (exposure stops, contrast, temperature, tint as -1..1), amounts B (saturation -1..1).
    pub rows: Vec<[[f32; 4]; 4]>,
    /// Per dab: (x, y, radius, feather), (flow, erase, 0, 0).
    pub dabs: Vec<[[f32; 4]; 2]>,
}

/// The mask settings summed at one pixel, each already weighted by its mask's coverage.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MaskSum {
    pub exposure: f32,
    pub contrast: f32,
    pub temperature: f32,
    pub tint: f32,
    pub saturation: f32,
}

impl MaskParams {
    /// Resolve `masks` (already clamped) for an upright photo of `display` pixels. Masks that
    /// change nothing are left out.
    pub fn resolve(masks: &[Mask], display: (u32, u32)) -> Self {
        let aspect = display.0.max(1) as f32 / display.1.max(1) as f32;
        let mut rows = Vec::new();
        let mut dabs = Vec::new();
        for m in masks.iter().filter(|m| !m.amounts.is_neutral()) {
            let (a, b) = match &m.shape {
                MaskShape::Linear { start, end } => {
                    ([start[0], start[1], end[0], end[1]], [KIND_LINEAR, 0.0, 0.0, 0.0])
                }
                MaskShape::Radial {
                    centre,
                    radius,
                    angle,
                    feather,
                    invert,
                } => (
                    [centre[0], centre[1], radius[0], radius[1]],
                    [
                        KIND_RADIAL,
                        angle.to_radians(),
                        *feather,
                        if *invert { 1.0 } else { 0.0 },
                    ],
                ),
                MaskShape::Brush { dabs: d } => {
                    let start = dabs.len() as f32;
                    dabs.extend(d.iter().map(dab_rows));
                    ([start, d.len() as f32, 0.0, 0.0], [KIND_BRUSH, 0.0, 0.0, 0.0])
                }
            };
            let LocalAmounts {
                exposure,
                contrast,
                temperature,
                tint,
                saturation,
            } = m.amounts;
            rows.push([
                a,
                b,
                [exposure, contrast / 100.0, temperature / 100.0, tint / 100.0],
                [saturation / 100.0, 0.0, 0.0, 0.0],
            ]);
        }
        Self { aspect, rows, dabs }
    }

    /// True when any mask changes the picture.
    pub fn on(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The summed settings at `disp`, a point of the upright photo (0..1).
    pub fn sum_at(&self, disp: [f32; 2]) -> MaskSum {
        let mut s = MaskSum::default();
        for r in &self.rows {
            let w = mask_weight(r, &self.dabs, disp, self.aspect);
            s.exposure += w * r[2][0];
            s.contrast += w * r[2][1];
            s.temperature += w * r[2][2];
            s.tint += w * r[2][3];
            s.saturation += w * r[3][0];
        }
        s
    }
}

fn dab_rows(d: &Dab) -> [[f32; 4]; 2] {
    [
        [d.at[0], d.at[1], d.radius, d.feather],
        [d.flow, if d.erase { 1.0 } else { 0.0 }, 0.0, 0.0],
    ]
}

/// A point in photo-height units, so distances are the same in x and y.
fn scaled(p: [f32; 2], aspect: f32) -> [f32; 2] {
    [p[0] * aspect, p[1]]
}

/// 1 inside a disc of `radius`, fading to 0 at its edge over `feather` of the radius.
pub(super) fn soft_disc(dist: f32, radius: f32, feather: f32) -> f32 {
    1.0 - smoothstep(1.0 - feather.max(MIN_FEATHER), 1.0, dist / radius)
}

/// How much the mask in `rows` covers `disp`, 0..1.
pub fn mask_weight(rows: &[[f32; 4]; 4], dabs: &[[[f32; 4]; 2]], disp: [f32; 2], aspect: f32) -> f32 {
    let [a, b, ..] = *rows;
    let q = scaled(disp, aspect);
    if b[0] == KIND_LINEAR {
        let s = scaled([a[0], a[1]], aspect);
        let e = scaled([a[2], a[3]], aspect);
        let v = [e[0] - s[0], e[1] - s[1]];
        let len2 = v[0] * v[0] + v[1] * v[1];
        if len2 < 1e-10 {
            return 0.0;
        }
        let t = ((q[0] - s[0]) * v[0] + (q[1] - s[1]) * v[1]) / len2;
        1.0 - smoothstep(0.0, 1.0, t)
    } else if b[0] == KIND_RADIAL {
        let c = scaled([a[0], a[1]], aspect);
        let d = [q[0] - c[0], q[1] - c[1]];
        // Into the ellipse's own axes: rotate back by its angle.
        let (sin, cos) = b[1].sin_cos();
        let local = [d[0] * cos + d[1] * sin, -d[0] * sin + d[1] * cos];
        let n = ((local[0] / a[2]).powi(2) + (local[1] / a[3]).powi(2)).sqrt();
        let w = soft_disc(n, 1.0, b[2]);
        if b[3] > 0.5 { 1.0 - w } else { w }
    } else {
        let (start, count) = (a[0] as usize, a[1] as usize);
        let mut w = 0.0f32;
        for d in &dabs[start..start + count] {
            let c = scaled([d[0][0], d[0][1]], aspect);
            let dist = ((q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2)).sqrt();
            let paint = soft_disc(dist, d[0][2], d[0][3]) * d[1][0];
            if d[1][1] > 0.5 {
                w *= 1.0 - paint;
            } else {
                w = w.max(paint);
            }
        }
        w
    }
}

/// Apply summed mask settings to linear Rec.2020 `rgb` (after exposure, before tone).
pub fn apply_masks(rgb: [f32; 3], s: &MaskSum) -> [f32; 3] {
    let mut c = [
        rgb[0] * (0.5 * s.temperature).exp2(),
        rgb[1] * (-0.25 * s.tint).exp2(),
        rgb[2] * (-0.5 * s.temperature).exp2(),
    ];
    let gain = s.exposure.exp2();
    c = c.map(|v| v * gain);
    let luma = |c: &[f32; 3]| c[0] * REC2020_LUMA[0] + c[1] * REC2020_LUMA[1] + c[2] * REC2020_LUMA[2];
    let l = luma(&c);
    if l > 1e-6 {
        let k = (1.0 + 0.6 * s.contrast).max(0.1);
        let l2 = MID_GREY * (l / MID_GREY).powf(k);
        c = c.map(|v| v * (l2 / l));
    }
    let l = luma(&c);
    c.map(|v| (l + (v - l) * (1.0 + s.saturation)).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(shape: MaskShape, exposure: f32) -> Mask {
        Mask {
            name: String::new(),
            shape,
            amounts: LocalAmounts {
                exposure,
                ..LocalAmounts::default()
            },
        }
    }

    fn linear() -> Mask {
        mask(
            MaskShape::Linear {
                start: [0.5, 0.2],
                end: [0.5, 0.6],
            },
            1.0,
        )
    }

    #[test]
    fn neutral_masks_are_left_out() {
        let p = MaskParams::resolve(&[mask(MaskShape::Brush { dabs: vec![] }, 0.0)], (60, 40));
        assert!(!p.on());
    }

    #[test]
    fn linear_gradient_fades_from_start_to_end() {
        let p = MaskParams::resolve(&[linear()], (60, 40));
        assert_eq!(p.sum_at([0.5, 0.1]).exposure, 1.0);
        assert!((p.sum_at([0.9, 0.4]).exposure - 0.5).abs() < 1e-5);
        assert_eq!(p.sum_at([0.5, 0.9]).exposure, 0.0);
    }

    #[test]
    fn radial_is_round_on_a_wide_photo_and_can_invert() {
        let shape = |invert| MaskShape::Radial {
            centre: [0.5, 0.5],
            radius: [0.2, 0.2],
            angle: 0.0,
            feather: 0.0,
            invert,
        };
        let p = MaskParams::resolve(&[mask(shape(false), 1.0)], (300, 100));
        // 0.15 photo heights to the right is 0.05 of the width: inside the circle.
        assert_eq!(p.sum_at([0.55, 0.5]).exposure, 1.0);
        assert_eq!(p.sum_at([0.5, 0.75]).exposure, 0.0);
        let inv = MaskParams::resolve(&[mask(shape(true), 1.0)], (300, 100));
        assert_eq!(inv.sum_at([0.55, 0.5]).exposure, 0.0);
        assert_eq!(inv.sum_at([0.5, 0.75]).exposure, 1.0);
    }

    #[test]
    fn radial_angle_turns_the_ellipse() {
        let shape = MaskShape::Radial {
            centre: [0.5, 0.5],
            radius: [0.3, 0.05],
            angle: 90.0,
            feather: 0.0,
            invert: false,
        };
        let p = MaskParams::resolve(&[mask(shape, 1.0)], (100, 100));
        assert_eq!(p.sum_at([0.5, 0.75]).exposure, 1.0, "long axis now runs down");
        assert_eq!(p.sum_at([0.75, 0.5]).exposure, 0.0);
    }

    #[test]
    fn brush_paints_and_erases_in_order() {
        let dab = |at: [f32; 2], erase| Dab {
            at,
            radius: 0.1,
            feather: 0.0,
            flow: 1.0,
            erase,
        };
        let shape = MaskShape::Brush {
            dabs: vec![
                dab([0.3, 0.5], false),
                dab([0.7, 0.5], false),
                dab([0.7, 0.5], true),
            ],
        };
        let p = MaskParams::resolve(&[mask(shape, 2.0)], (100, 100));
        assert_eq!(p.dabs.len(), 3);
        assert_eq!(p.sum_at([0.3, 0.5]).exposure, 2.0);
        assert_eq!(p.sum_at([0.7, 0.5]).exposure, 0.0, "erased");
        assert_eq!(p.sum_at([0.5, 0.1]).exposure, 0.0);
    }

    #[test]
    fn masks_add_up() {
        let p = MaskParams::resolve(&[linear(), linear()], (60, 40));
        assert_eq!(p.sum_at([0.5, 0.1]).exposure, 2.0);
    }

    #[test]
    fn mask_settings_change_pixels_as_expected() {
        let grey = [0.18; 3];
        assert_eq!(apply_masks(grey, &MaskSum::default()), grey);
        let up = apply_masks(
            grey,
            &MaskSum {
                exposure: 1.0,
                ..MaskSum::default()
            },
        );
        assert!((up[0] - 0.36).abs() < 1e-5);
        let warm = apply_masks(
            grey,
            &MaskSum {
                temperature: 0.5,
                ..MaskSum::default()
            },
        );
        assert!(warm[0] > warm[1] && warm[1] > warm[2]);
        let flat = apply_masks(
            [0.3, 0.1, 0.05],
            &MaskSum {
                saturation: -1.0,
                ..MaskSum::default()
            },
        );
        assert!((flat[0] - flat[2]).abs() < 1e-6);
        // Contrast keeps mid grey and pushes brighter tones up.
        let c = MaskSum {
            contrast: 0.5,
            ..MaskSum::default()
        };
        assert!((apply_masks(grey, &c)[1] - 0.18).abs() < 1e-5);
        assert!(apply_masks([0.5; 3], &c)[1] > 0.5);
    }
}
