//! Tone curve: the parametric curve (four region sliders) and the point curves (master and
//! per channel), baked into one lookup table that the CPU and GPU pipelines share.
//!
//! The table works on gamma-encoded values (see [`CURVE_GAMMA`]), so the curve's x axis spreads
//! the tones evenly from black to white, as in Lightroom's curve panel.

use crate::recipe::{CurvePoint, ToneCurve};

/// Number of entries in the baked table. Lookups interpolate linearly between entries.
pub const LUT_SIZE: usize = 256;

/// Gamma of the domain the curve works in.
pub const CURVE_GAMMA: f32 = 2.2;

/// The baked curve: for each input level 0..=255 (scaled to 0..1), the red, green and blue output.
pub type CurveLut = [[f32; 3]; LUT_SIZE];

/// The table of a curve that changes nothing.
pub const IDENTITY_LUT: CurveLut = {
    let mut lut = [[0.0; 3]; LUT_SIZE];
    let mut i = 0;
    while i < LUT_SIZE {
        let x = i as f32 / (LUT_SIZE - 1) as f32;
        lut[i] = [x, x, x];
        i += 1;
    }
    lut
};

/// Largest change the parametric sliders make at full strength, as a fraction of the range.
const PARAMETRIC_STRENGTH: f32 = 0.15;

/// Bake the whole tone curve into a table: parametric curve, then the master point curve, then
/// each channel's point curve.
pub fn bake(curve: &ToneCurve) -> CurveLut {
    let master = Spline::new(&curve.point);
    let channels = [
        Spline::new(&curve.red),
        Spline::new(&curve.green),
        Spline::new(&curve.blue),
    ];
    let mut lut = [[0.0; 3]; LUT_SIZE];
    let mut prev = [0.0f32; 3];
    for (i, entry) in lut.iter_mut().enumerate() {
        let x = i as f32 / (LUT_SIZE - 1) as f32;
        let m = master.eval(parametric(curve, x));
        for c in 0..3 {
            // Keep the table non-decreasing so no tone ever swaps places with a brighter one.
            let v = channels[c].eval(m).clamp(0.0, 1.0);
            entry[c] = if i == 0 { v } else { v.max(prev[c]) };
            prev[c] = entry[c];
        }
    }
    lut
}

/// Look up channel `c` of `x`. Inputs outside 0..1 continue the curve with slope 1, so values the
/// tone stage left above white are not cut off here.
pub fn apply(lut: &CurveLut, c: usize, x: f32) -> f32 {
    let last = (LUT_SIZE - 1) as f32;
    if x <= 0.0 {
        return lut[0][c] + x;
    }
    if x >= 1.0 {
        return lut[LUT_SIZE - 1][c] + (x - 1.0);
    }
    let f = x * last;
    let i = (f as usize).min(LUT_SIZE - 2);
    let t = f - i as f32;
    lut[i][c] + (lut[i + 1][c] - lut[i][c]) * t
}

/// True when the curve changes nothing, so callers can skip it.
pub fn is_identity(curve: &ToneCurve) -> bool {
    *curve == ToneCurve::default()
}

/// The parametric curve: four smooth bumps, one per region (shadows, darks, lights, highlights).
/// The three split points set where the regions meet, as in Lightroom.
fn parametric(curve: &ToneCurve, x: f32) -> f32 {
    let s1 = (curve.split_shadows / 100.0).clamp(0.05, 0.95);
    let s2 = (curve.split_midtones / 100.0).clamp(s1 + 0.01, 0.97);
    let s3 = (curve.split_highlights / 100.0).clamp(s2 + 0.01, 0.99);
    let centers = [s1 * 0.5, (s1 + s2) * 0.5, (s2 + s3) * 0.5, (s3 + 1.0) * 0.5];
    let amounts = [curve.shadows, curve.darks, curve.lights, curve.highlights];
    let mut y = x;
    for i in 0..4 {
        let left = if i == 0 { 0.0 } else { centers[i - 1] };
        let right = if i == 3 { 1.0 } else { centers[i + 1] };
        y += amounts[i] / 100.0 * PARAMETRIC_STRENGTH * window(x, left, centers[i], right);
    }
    y.clamp(0.0, 1.0)
}

/// A raised-cosine bump: 1 at `center`, falling smoothly to 0 at `left` and `right`.
fn window(x: f32, left: f32, center: f32, right: f32) -> f32 {
    let t = if x < center {
        if x <= left {
            return 0.0;
        }
        (center - x) / (center - left)
    } else {
        if x >= right {
            return 0.0;
        }
        (x - center) / (right - center)
    };
    0.5 * (1.0 + (std::f32::consts::PI * t).cos())
}

/// Monotone cubic interpolation (Fritsch-Carlson) through the curve's points, on 0..1 axes.
/// Monotone, so the curve never overshoots between points the way a plain spline can.
struct Spline {
    xs: Vec<f32>,
    ys: Vec<f32>,
    slopes: Vec<f32>,
}

impl Spline {
    fn new(points: &[CurvePoint]) -> Self {
        let mut pts: Vec<(f32, f32)> = points
            .iter()
            .map(|p| ((p.x / 255.0).clamp(0.0, 1.0), (p.y / 255.0).clamp(0.0, 1.0)))
            .collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-6);
        if pts.len() < 2 {
            pts = vec![(0.0, 0.0), (1.0, 1.0)];
        }
        let n = pts.len();
        let xs: Vec<f32> = pts.iter().map(|p| p.0).collect();
        let ys: Vec<f32> = pts.iter().map(|p| p.1).collect();
        let d: Vec<f32> = (0..n - 1)
            .map(|i| (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]))
            .collect();
        let mut m = vec![0.0; n];
        m[0] = d[0];
        m[n - 1] = d[n - 2];
        for i in 1..n - 1 {
            m[i] = if d[i - 1] * d[i] <= 0.0 {
                0.0
            } else {
                (d[i - 1] + d[i]) * 0.5
            };
        }
        for i in 0..n - 1 {
            if d[i] == 0.0 {
                m[i] = 0.0;
                m[i + 1] = 0.0;
                continue;
            }
            let a = m[i] / d[i];
            let b = m[i + 1] / d[i];
            let h = a * a + b * b;
            if h > 9.0 {
                let t = 3.0 / h.sqrt();
                m[i] = t * a * d[i];
                m[i + 1] = t * b * d[i];
            }
        }
        Self { xs, ys, slopes: m }
    }

    fn eval(&self, x: f32) -> f32 {
        let n = self.xs.len();
        if x <= self.xs[0] {
            return self.ys[0];
        }
        if x >= self.xs[n - 1] {
            return self.ys[n - 1];
        }
        let i = self.xs.partition_point(|&v| v <= x) - 1;
        let h = self.xs[i + 1] - self.xs[i];
        let t = (x - self.xs[i]) / h;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * self.ys[i]
            + (t3 - 2.0 * t2 + t) * h * self.slopes[i]
            + (-2.0 * t3 + 3.0 * t2) * self.ys[i + 1]
            + (t3 - t2) * h * self.slopes[i + 1]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f32, y: f32) -> CurvePoint {
        CurvePoint { x, y }
    }

    #[test]
    fn default_curve_is_identity() {
        let lut = bake(&ToneCurve::default());
        for (i, e) in lut.iter().enumerate() {
            let x = i as f32 / 255.0;
            for v in e {
                assert!((v - x).abs() < 1e-5, "{i}: {e:?}");
            }
        }
        for x in [-0.2, 0.0, 0.37, 1.0, 1.4] {
            assert!((apply(&lut, 1, x) - x).abs() < 1e-5, "{x}");
        }
        assert!(is_identity(&ToneCurve::default()));
        // The shortcut table matches a baked neutral curve.
        for (a, b) in lut.iter().zip(IDENTITY_LUT.iter()) {
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 1e-5, "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn s_curve_adds_contrast_and_stays_monotone() {
        let curve = ToneCurve {
            point: vec![pt(0.0, 0.0), pt(64.0, 48.0), pt(192.0, 208.0), pt(255.0, 255.0)],
            ..Default::default()
        };
        let lut = bake(&curve);
        assert!(apply(&lut, 0, 0.25) < 0.24);
        assert!(apply(&lut, 0, 0.75) > 0.76);
        assert!((apply(&lut, 0, 0.5) - 0.5).abs() < 0.02);
        assert!(lut.windows(2).all(|w| (0..3).all(|c| w[1][c] >= w[0][c])));
    }

    #[test]
    fn channel_curve_moves_only_its_channel() {
        let curve = ToneCurve {
            blue: vec![pt(0.0, 0.0), pt(128.0, 150.0), pt(255.0, 255.0)],
            ..Default::default()
        };
        let lut = bake(&curve);
        assert!(apply(&lut, 2, 0.5) > 0.55);
        assert!((apply(&lut, 0, 0.5) - 0.5).abs() < 1e-5);
        assert!((apply(&lut, 1, 0.5) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn parametric_regions_move_their_tones() {
        let at = |c: ToneCurve, x: f32| apply(&bake(&c), 1, x);
        let shadows = ToneCurve {
            shadows: 100.0,
            ..Default::default()
        };
        assert!(at(shadows.clone(), 0.12) > 0.17);
        assert!((at(shadows, 0.9) - 0.9).abs() < 1e-4);
        let highlights = ToneCurve {
            highlights: -100.0,
            ..Default::default()
        };
        assert!(at(highlights.clone(), 0.88) < 0.83);
        assert!((at(highlights, 0.1) - 0.1).abs() < 1e-4);
        // Endpoints stay put whatever the sliders say.
        let all = ToneCurve {
            shadows: 100.0,
            darks: 100.0,
            lights: -100.0,
            highlights: -100.0,
            ..Default::default()
        };
        let lut = bake(&all);
        assert!(lut[0][0].abs() < 1e-5 && (lut[255][0] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn moving_a_split_moves_the_region() {
        let base = ToneCurve {
            darks: 100.0,
            ..Default::default()
        };
        let moved = ToneCurve {
            split_shadows: 10.0,
            split_midtones: 30.0,
            ..base.clone()
        };
        // Darks centre moves from 0.375 to 0.2.
        assert!(apply(&bake(&moved), 0, 0.2) > apply(&bake(&base), 0, 0.2));
    }

    #[test]
    fn bad_points_fall_back_safely() {
        for pts in [
            vec![],
            vec![pt(10.0, 10.0)],
            vec![pt(300.0, -5.0), pt(-1.0, 400.0)],
        ] {
            let lut = bake(&ToneCurve {
                point: pts,
                ..Default::default()
            });
            assert!(
                lut.iter()
                    .flatten()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            );
        }
    }
}
