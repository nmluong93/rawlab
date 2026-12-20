//! Local adjustments, CPU reference: how much each mask covers a point of the upright photo
//! (its shape, Amount and luminance or color range), and what the summed mask settings do to a
//! pixel. `develop.wgsl` has the same functions
//! (`mask_weight`, `apply_masks`); the GPU reads [`MaskParams::rows`] and [`MaskParams::dabs`].

use crate::color::{self, Mat3, REC2020_LUMA};
use crate::local::LocalSample;
use crate::recipe::{COVERAGE_PER_SLOT, Coverage, Dab, LocalAmounts, Mask, MaskRange, MaskShape};

use super::local_adjust::{CLARITY_STRENGTH, LocalDetail, TEXTURE_STRENGTH, local_detail};
use super::smoothstep;
use super::tone::TONE_GAMMA;

/// Smallest feather used, so a hard edge never divides by zero.
const MIN_FEATHER: f32 = 1e-3;
/// Mid grey that mask contrast pivots around (linear).
const MID_GREY: f32 = 0.18;
/// Stops a mask's Highlights or Shadows at 100 moves the tones it reaches fully.
const MASK_TONE_STOPS: f32 = 1.0;
/// Perceptual brightness (0..1) where a mask's Highlights start and reach full effect, and
/// where its Shadows are full and stop.
const MASK_HIGHLIGHTS: [f32; 2] = [0.4, 1.0];
const MASK_SHADOWS: [f32; 2] = [0.0, 0.6];

/// Mask shape kinds as the shader numbers them.
const KIND_LINEAR: f32 = 0.0;
const KIND_RADIAL: f32 = 1.0;
const KIND_BRUSH: f32 = 2.0;
/// An AI mask's coverage grid, packed into the dab buffer eight values a slot.
const KIND_COVERAGE: f32 = 3.0;

/// Range kinds as the shader numbers them.
const RANGE_NONE: f32 = 0.0;
const RANGE_LUMINANCE: f32 = 1.0;
const RANGE_COLOR: f32 = 2.0;
/// Gamma that turns linear luminance into the perceptual 0..1 brightness the luminance range
/// sliders work on.
const RANGE_GAMMA: f32 = 2.2;
/// Smoothness 100 fades over this much perceptual brightness on each side.
const RANGE_SMOOTHNESS: f32 = 0.25;
/// Color range: half-width of the hue band at width 0 and 100 (degrees), and how far past it
/// the weight fades out.
const HUE_WIDTH_MIN_DEG: f32 = 10.0;
const HUE_WIDTH_MAX_DEG: f32 = 90.0;
const HUE_FADE_DEG: f32 = 15.0;
/// Oklab chroma below which a color counts as gray (left out of a color range), and where it
/// counts fully.
const GRAY_CHROMA: [f32; 2] = [0.01, 0.04];

/// Rows per mask in [`MaskParams::rows`] and the shader.
pub const MASK_ROWS: usize = 6;

/// The masks resolved for the pipeline: six rows per mask (the shader's layout) and every
/// brush dab as two rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MaskParams {
    /// Width over height of the upright photo.
    pub aspect: f32,
    /// Per mask: shape A, shape B (kind, angle in radians, feather, invert), amounts A
    /// (exposure stops, contrast, temperature, tint as -1..1), amounts B (saturation,
    /// highlights, shadows as -1..1, clarity as a detail gain), range A (amount 0..1, range
    /// kind, two range values), range B (two more range values, then dehaze -1..1 and texture
    /// as a detail gain).
    /// Luminance range: low, high (perceptual 0..1), then fade, unused. Color range: the hue's
    /// Oklab direction (cos, sin), then the cosines where the weight is 0 and 1.
    pub rows: Vec<[[f32; 4]; MASK_ROWS]>,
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
    pub highlights: f32,
    pub shadows: f32,
    /// Texture and Clarity as detail gains, like `DevelopParams::texture` and `clarity`.
    pub texture: f32,
    pub clarity: f32,
    pub dehaze: f32,
}

impl MaskParams {
    /// Resolve `masks` (already clamped) for an upright photo of `display` pixels. Masks that
    /// change nothing are left out.
    pub fn resolve(masks: &[Mask], display: (u32, u32)) -> Self {
        let aspect = display.0.max(1) as f32 / display.1.max(1) as f32;
        let mut rows = Vec::new();
        let mut dabs = Vec::new();
        for m in masks
            .iter()
            .filter(|m| !m.amounts.is_neutral() && m.refine.amount > 0.0)
        {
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
                MaskShape::Ai { coverage, invert, .. } => {
                    let start = dabs.len() as f32;
                    dabs.extend(coverage_slots(coverage));
                    (
                        [start, coverage.width as f32, coverage.height as f32, 0.0],
                        [KIND_COVERAGE, if *invert { 1.0 } else { 0.0 }, 0.0, 0.0],
                    )
                }
            };
            let LocalAmounts {
                exposure,
                contrast,
                temperature,
                tint,
                saturation,
                highlights,
                shadows,
                texture,
                clarity,
                dehaze,
            } = m.amounts;
            let (range_a, range_b) = range_rows(&m.refine.range);
            rows.push([
                a,
                b,
                [exposure, contrast / 100.0, temperature / 100.0, tint / 100.0],
                [
                    saturation / 100.0,
                    highlights / 100.0,
                    shadows / 100.0,
                    clarity / 100.0 * CLARITY_STRENGTH,
                ],
                [m.refine.amount / 100.0, range_a[0], range_a[1], range_a[2]],
                [
                    range_b[0],
                    range_b[1],
                    dehaze / 100.0,
                    texture / 100.0 * TEXTURE_STRENGTH,
                ],
            ]);
        }
        Self { aspect, rows, dabs }
    }

    /// True when any mask changes the picture.
    pub fn on(&self) -> bool {
        !self.rows.is_empty()
    }

    /// The summed settings at `disp`, a point of the upright photo (0..1), for the pixel `rgb`
    /// (linear Rec.2020, which the ranges look at; `to_srgb` turns it into linear sRGB for the
    /// color range).
    pub fn sum_at(&self, disp: [f32; 2], rgb: [f32; 3], to_srgb: &Mat3) -> MaskSum {
        let mut s = MaskSum::default();
        for r in &self.rows {
            let w = mask_weight(r, &self.dabs, disp, self.aspect) * r[4][0] * range_weight(r, rgb, to_srgb);
            s.exposure += w * r[2][0];
            s.contrast += w * r[2][1];
            s.temperature += w * r[2][2];
            s.tint += w * r[2][3];
            s.saturation += w * r[3][0];
            s.highlights += w * r[3][1];
            s.shadows += w * r[3][2];
            s.clarity += w * r[3][3];
            s.dehaze += w * r[5][2];
            s.texture += w * r[5][3];
        }
        s
    }
}

/// The range's kind and values, as [`MaskParams::rows`] holds them.
fn range_rows(range: &MaskRange) -> ([f32; 3], [f32; 2]) {
    match *range {
        MaskRange::None => ([RANGE_NONE, 0.0, 0.0], [0.0; 2]),
        MaskRange::Luminance {
            low,
            high,
            smoothness,
        } => (
            [RANGE_LUMINANCE, low / 100.0, high / 100.0],
            [smoothness / 100.0 * RANGE_SMOOTHNESS + 1e-3, 0.0],
        ),
        MaskRange::Color { hue, width } => {
            let half = HUE_WIDTH_MIN_DEG + (HUE_WIDTH_MAX_DEG - HUE_WIDTH_MIN_DEG) * width / 100.0;
            let (sin, cos) = hue.to_radians().sin_cos();
            let inner = half.to_radians().cos();
            let outer = (half + HUE_FADE_DEG).min(180.0).to_radians().cos();
            ([RANGE_COLOR, cos, sin], [outer, inner])
        }
    }
}

/// How much the mask's range lets it apply to the pixel `rgb` (linear Rec.2020), 0..1.
pub fn range_weight(rows: &[[f32; 4]; MASK_ROWS], rgb: [f32; 3], to_srgb: &Mat3) -> f32 {
    let (a, b) = (rows[4], rows[5]);
    if a[1] == RANGE_LUMINANCE {
        let l =
            (rgb[0] * REC2020_LUMA[0] + rgb[1] * REC2020_LUMA[1] + rgb[2] * REC2020_LUMA[2]).clamp(0.0, 1.0);
        let v = l.powf(1.0 / RANGE_GAMMA);
        let (low, high, fade) = (a[2], a[3], b[0]);
        smoothstep(low - fade, low, v) * (1.0 - smoothstep(high, high + fade, v))
    } else if a[1] == RANGE_COLOR {
        let [_, ok_a, ok_b] = color::srgb_to_oklab(color::mul_vec(to_srgb, rgb));
        let chroma = (ok_a * ok_a + ok_b * ok_b).sqrt();
        if chroma < 1e-6 {
            return 0.0;
        }
        let along = (ok_a * a[2] + ok_b * a[3]) / chroma;
        smoothstep(b[0], b[1], along) * smoothstep(GRAY_CHROMA[0], GRAY_CHROMA[1], chroma)
    } else {
        1.0
    }
}

fn dab_rows(d: &Dab) -> [[f32; 4]; 2] {
    [
        [d.at[0], d.at[1], d.radius, d.feather],
        [d.flow, if d.erase { 1.0 } else { 0.0 }, 0.0, 0.0],
    ]
}

/// A coverage grid as dab-buffer slots: eight values (0..1) a slot, in two rows of four.
fn coverage_slots(c: &Coverage) -> impl Iterator<Item = [[f32; 4]; 2]> + '_ {
    c.values.chunks(COVERAGE_PER_SLOT).map(|chunk| {
        let mut slot = [[0.0; 4]; 2];
        for (k, &v) in chunk.iter().enumerate() {
            slot[k / 4][k % 4] = v as f32 / 255.0;
        }
        slot
    })
}

/// The coverage grid of `w` x `h` values starting at slot `start`, sampled smoothly at `disp`
/// (0..1 over the photo), the edge cells held beyond the edge.
fn coverage_at(dabs: &[[[f32; 4]; 2]], start: usize, w: usize, h: usize, disp: [f32; 2]) -> f32 {
    if w == 0 || h == 0 {
        return 0.0;
    }
    let value = |x: usize, y: usize| {
        let k = y * w + x;
        dabs[start + k / COVERAGE_PER_SLOT][(k % COVERAGE_PER_SLOT) / 4][k % 4]
    };
    let gx = (disp[0] * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let gy = (disp[1] * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (gx.floor() as usize, gy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (gx - x0 as f32, gy - y0 as f32);
    let top = value(x0, y0) * (1.0 - fx) + value(x1, y0) * fx;
    let bottom = value(x0, y1) * (1.0 - fx) + value(x1, y1) * fx;
    top * (1.0 - fy) + bottom * fy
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
pub fn mask_weight(rows: &[[f32; 4]; MASK_ROWS], dabs: &[[[f32; 4]; 2]], disp: [f32; 2], aspect: f32) -> f32 {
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
    } else if b[0] == KIND_COVERAGE {
        let w = coverage_at(dabs, a[0] as usize, a[1] as usize, a[2] as usize, disp);
        if b[1] > 0.5 { 1.0 - w } else { w }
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

/// Apply summed mask settings to linear Rec.2020 `rgb` (after exposure, before tone). `cam`
/// and `ls` are the pixel before white balance and its guide values, which Texture, Clarity
/// and Dehaze read; `exposure_gain` is the global exposure, which scales the haze estimate.
pub fn apply_masks(
    rgb: [f32; 3],
    cam: [f32; 3],
    ls: LocalSample,
    s: &MaskSum,
    exposure_gain: f32,
) -> [f32; 3] {
    let mut c = [
        rgb[0] * (0.5 * s.temperature).exp2(),
        rgb[1] * (-0.25 * s.tint).exp2(),
        rgb[2] * (-0.5 * s.temperature).exp2(),
    ];
    let gain = s.exposure.exp2();
    c = c.map(|v| v * gain);
    let luma = |c: &[f32; 3]| c[0] * REC2020_LUMA[0] + c[1] * REC2020_LUMA[1] + c[2] * REC2020_LUMA[2];
    if s.highlights != 0.0 || s.shadows != 0.0 {
        let v = luma(&c).clamp(0.0, 1.0).powf(1.0 / TONE_GAMMA);
        let high = smoothstep(MASK_HIGHLIGHTS[0], MASK_HIGHLIGHTS[1], v);
        let low = 1.0 - smoothstep(MASK_SHADOWS[0], MASK_SHADOWS[1], v);
        let stops = MASK_TONE_STOPS * (s.highlights * high + s.shadows * low);
        c = c.map(|v| v * stops.exp2());
    }
    if s.texture != 0.0 || s.clarity != 0.0 || s.dehaze != 0.0 {
        let d = LocalDetail {
            texture: s.texture,
            clarity: s.clarity,
            dehaze: s.dehaze,
        };
        c = local_detail(c, cam, ls, d, exposure_gain);
    }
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

    /// The summed settings at `d` for a mid-grey pixel.
    fn at(p: &MaskParams, d: [f32; 2]) -> MaskSum {
        p.sum_at(d, [0.18; 3], &color::IDENTITY)
    }

    #[test]
    fn an_ai_mask_follows_its_coverage_grid() {
        use crate::recipe::{AiTarget, Coverage};
        // Left column covered, right not, on a 2 x 2 grid; then the same, inverted.
        let coverage = Coverage {
            width: 2,
            height: 2,
            values: vec![255, 0, 255, 0],
        };
        for invert in [false, true] {
            let shape = MaskShape::Ai {
                target: AiTarget::Subject,
                coverage: coverage.clone(),
                invert,
            };
            let p = MaskParams::resolve(&[mask(shape, 1.0)], (60, 40));
            assert_eq!(p.dabs.len(), 1, "four values fit one slot");
            let w = |x: f32| mask_weight(&p.rows[0], &p.dabs, [x, 0.5], p.aspect);
            let (left, mid, right) = if invert { (0.0, 0.5, 1.0) } else { (1.0, 0.5, 0.0) };
            assert!((w(0.1) - left).abs() < 1e-6);
            assert!((w(0.5) - mid).abs() < 1e-6, "halfway between cells");
            assert!((w(0.9) - right).abs() < 1e-6);
        }
        // An empty grid (dropped by clamping) covers nothing.
        let empty = MaskShape::Ai {
            target: AiTarget::Sky,
            coverage: Coverage::default(),
            invert: false,
        };
        let p = MaskParams::resolve(&[mask(empty, 1.0)], (60, 40));
        assert_eq!(mask_weight(&p.rows[0], &p.dabs, [0.5, 0.5], p.aspect), 0.0);
    }

    fn mask(shape: MaskShape, exposure: f32) -> Mask {
        Mask {
            refine: Default::default(),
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
        assert_eq!(at(&p, [0.5, 0.1]).exposure, 1.0);
        assert!((at(&p, [0.9, 0.4]).exposure - 0.5).abs() < 1e-5);
        assert_eq!(at(&p, [0.5, 0.9]).exposure, 0.0);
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
        assert_eq!(at(&p, [0.55, 0.5]).exposure, 1.0);
        assert_eq!(at(&p, [0.5, 0.75]).exposure, 0.0);
        let inv = MaskParams::resolve(&[mask(shape(true), 1.0)], (300, 100));
        assert_eq!(at(&inv, [0.55, 0.5]).exposure, 0.0);
        assert_eq!(at(&inv, [0.5, 0.75]).exposure, 1.0);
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
        assert_eq!(at(&p, [0.5, 0.75]).exposure, 1.0, "long axis now runs down");
        assert_eq!(at(&p, [0.75, 0.5]).exposure, 0.0);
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
        assert_eq!(at(&p, [0.3, 0.5]).exposure, 2.0);
        assert_eq!(at(&p, [0.7, 0.5]).exposure, 0.0, "erased");
        assert_eq!(at(&p, [0.5, 0.1]).exposure, 0.0);
    }

    fn refined(range: MaskRange, amount: f32) -> Mask {
        let mut m = mask(
            MaskShape::Radial {
                centre: [0.5, 0.5],
                radius: [2.0, 2.0],
                angle: 0.0,
                feather: 0.0,
                invert: false,
            },
            1.0,
        );
        m.refine = crate::recipe::MaskRefine { amount, range };
        m
    }

    #[test]
    fn amount_scales_the_mask_and_zero_leaves_it_out() {
        let p = MaskParams::resolve(&[refined(MaskRange::None, 40.0)], (60, 40));
        assert!((at(&p, [0.5, 0.5]).exposure - 0.4).abs() < 1e-6);
        assert!(!MaskParams::resolve(&[refined(MaskRange::None, 0.0)], (60, 40)).on());
    }

    #[test]
    fn a_luminance_range_keeps_only_its_tones() {
        let range = MaskRange::Luminance {
            low: 60.0,
            high: 100.0,
            smoothness: 0.0,
        };
        let p = MaskParams::resolve(&[refined(range, 100.0)], (60, 40));
        let sum = |rgb| p.sum_at([0.5, 0.5], rgb, &color::IDENTITY).exposure;
        assert_eq!(sum([0.8; 3]), 1.0, "bright tones are in");
        assert_eq!(sum([0.05; 3]), 0.0, "shadows are out");
    }

    #[test]
    fn a_color_range_keeps_only_its_hue_and_leaves_grays_out() {
        // Oklab hue of pure sRGB blue is about 264 degrees.
        let range = MaskRange::Color {
            hue: 264.0,
            width: 20.0,
        };
        let p = MaskParams::resolve(&[refined(range, 100.0)], (60, 40));
        let sum = |rgb| p.sum_at([0.5, 0.5], rgb, &color::IDENTITY).exposure;
        assert!(sum([0.05, 0.1, 0.6]) > 0.99, "blue is in");
        assert_eq!(sum([0.6, 0.1, 0.05]), 0.0, "red is out");
        assert_eq!(sum([0.3; 3]), 0.0, "gray is out");
    }

    #[test]
    fn masks_add_up() {
        let p = MaskParams::resolve(&[linear(), linear()], (60, 40));
        assert_eq!(at(&p, [0.5, 0.1]).exposure, 2.0);
    }

    #[test]
    fn mask_settings_change_pixels_as_expected() {
        // A pixel whose camera RGB equals its working RGB, with flat guides at its level.
        let px = |rgb: [f32; 3], s: &MaskSum| apply_masks(rgb, rgb, LocalSample::default(), s, 1.0);
        let grey = [0.18; 3];
        assert_eq!(px(grey, &MaskSum::default()), grey);
        let up = px(
            grey,
            &MaskSum {
                exposure: 1.0,
                ..MaskSum::default()
            },
        );
        assert!((up[0] - 0.36).abs() < 1e-5);
        let warm = px(
            grey,
            &MaskSum {
                temperature: 0.5,
                ..MaskSum::default()
            },
        );
        assert!(warm[0] > warm[1] && warm[1] > warm[2]);
        let flat = px(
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
        assert!((px(grey, &c)[1] - 0.18).abs() < 1e-5);
        assert!(px([0.5; 3], &c)[1] > 0.5);
    }

    #[test]
    fn mask_highlights_and_shadows_move_only_their_tones() {
        let px = |rgb: [f32; 3], s: &MaskSum| apply_masks(rgb, rgb, LocalSample::default(), s, 1.0);
        let dark = [0.01; 3];
        let bright = [0.8; 3];
        let lift = MaskSum {
            shadows: 1.0,
            ..MaskSum::default()
        };
        assert!(px(dark, &lift)[1] > 0.015, "shadows lift dark tones");
        assert!((px(bright, &lift)[1] - 0.8).abs() < 1e-6, "and leave bright ones");
        let tame = MaskSum {
            highlights: -1.0,
            ..MaskSum::default()
        };
        assert!(px(bright, &tame)[1] < 0.6, "highlights darken bright tones");
        assert!((px(dark, &tame)[1] - 0.01).abs() < 1e-6, "and leave dark ones");
    }

    #[test]
    fn mask_clarity_and_dehaze_use_the_guides_like_the_global_sliders() {
        // The pixel is a stop above its blurred surroundings: local detail.
        let rgb = [0.3; 3];
        let lp = 0.3f32.log2();
        let ls = LocalSample {
            clarity_base: lp - 1.0,
            texture_base: lp - 1.0,
            tone_base: lp,
            haze: 0.5,
            chroma: [1.0; 2],
        };
        let px = |s: &MaskSum| apply_masks(rgb, rgb, ls, s, 1.0);
        let more = |s: MaskSum| px(&s)[1] > 0.3;
        assert!(more(MaskSum {
            clarity: 1.0,
            ..MaskSum::default()
        }));
        assert!(more(MaskSum {
            texture: 1.0,
            ..MaskSum::default()
        }));
        let hazy = px(&MaskSum {
            dehaze: 1.0,
            ..MaskSum::default()
        });
        assert!(hazy[1] < 0.3, "dehaze removes the haze veil, darkening");
        let d = LocalDetail {
            dehaze: 1.0,
            ..LocalDetail::default()
        };
        assert_eq!(
            hazy,
            local_detail(rgb, rgb, ls, d, 1.0),
            "same math as the global slider"
        );
    }
}
