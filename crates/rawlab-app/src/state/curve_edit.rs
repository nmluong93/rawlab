//! Point curve editing as pure functions: add, move, remove and hit-test points, and the curve
//! line the editor draws.

use rawlab_core::{CurvePoint, ToneCurve};

use super::slider::CurveChannel;

/// How close (in curve units, 0..255) two points may get on the x axis.
const MIN_POINT_GAP: f32 = 2.0;

/// Add a point to a curve, keeping the points sorted by x. Returns the new points and the
/// index of the added point. A click right on top of an existing point selects it instead.
pub fn add_curve_point(points: &[CurvePoint], x: f32, y: f32) -> (Vec<CurvePoint>, usize) {
    let (x, y) = (x.clamp(0.0, 255.0), y.clamp(0.0, 255.0));
    if let Some(i) = points.iter().position(|p| (p.x - x).abs() < MIN_POINT_GAP) {
        return (points.to_vec(), i);
    }
    let i = points.partition_point(|p| p.x < x);
    let mut v = points.to_vec();
    v.insert(i, CurvePoint { x, y });
    (v, i)
}

/// Move point `i`. Points keep their order: x stays between the neighbours. The first and last
/// points move only up and down.
pub fn move_curve_point(points: &[CurvePoint], i: usize, x: f32, y: f32) -> Vec<CurvePoint> {
    let mut v = points.to_vec();
    let Some(p) = v.get(i).copied() else { return v };
    let last = v.len() - 1;
    let x = if i == 0 || i == last {
        p.x
    } else {
        x.clamp(v[i - 1].x + MIN_POINT_GAP, v[i + 1].x - MIN_POINT_GAP)
    };
    v[i] = CurvePoint {
        x,
        y: y.clamp(0.0, 255.0),
    };
    v
}

/// Remove point `i`. The first and last points stay.
pub fn remove_curve_point(points: &[CurvePoint], i: usize) -> Vec<CurvePoint> {
    let mut v = points.to_vec();
    if i > 0 && i + 1 < v.len() {
        v.remove(i);
    }
    v
}

/// The point within `radius` (curve units) of (x, y), nearest first.
pub fn nearest_curve_point(points: &[CurvePoint], x: f32, y: f32, radius: f32) -> Option<usize> {
    points
        .iter()
        .enumerate()
        .map(|(i, p)| (i, (p.x - x).hypot(p.y - y)))
        .filter(|(_, d)| *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The curve to draw in the editor for one channel, as 256 output values (0..255). The RGB view
/// includes the parametric sliders, because they shape the same master curve.
pub fn curve_display(curve: &ToneCurve, ch: CurveChannel) -> Vec<f32> {
    let mut only = ToneCurve::default();
    match ch {
        CurveChannel::Rgb => {
            only = ToneCurve {
                red: only.red,
                green: only.green,
                blue: only.blue,
                ..curve.clone()
            }
        }
        _ => *ch.points_mut(&mut only) = ch.points(curve).clone(),
    }
    let c = match ch {
        CurveChannel::Green => 1,
        CurveChannel::Blue => 2,
        _ => 0,
    };
    rawlab_core::curve::bake(&only)
        .iter()
        .map(|e| e[c] * 255.0)
        .collect()
}

/// Whether a curve drag's move starts a new undo step: only the first move of a drag on an
/// existing point. A drag that began by adding a point already started its step.
pub fn drag_move_begins_edit(drag_started: bool, point_added: bool) -> bool {
    drag_started && !point_added
}
