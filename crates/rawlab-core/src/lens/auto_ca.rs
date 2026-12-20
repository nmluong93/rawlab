//! Measuring lateral chromatic aberration from the sensor data, for Remove Chromatic Aberration
//! on files without lens data.
//!
//! Lateral CA makes the red and blue images slightly larger or smaller than the green one, so
//! edges get colored fringes that grow toward the corners. We look for the radial scale of red
//! (and of blue) that best lines its edges up with green's: at strong radial edges away from the
//! centre, compare the radial gradient of green with that of the other channel read at a scaled
//! position, and keep the scale with the highest normalized correlation.

use rayon::prelude::*;

use crate::decode::RawFrame;

/// Largest CA scale searched, either way (0.4 %: about 14 pixels at the corner of 24 MP).
const MAX_SCALE: f32 = 0.004;
/// Candidate edges are looked for on every `GRID`-th 2x2 tile in each direction.
const GRID: usize = 4;
/// Step of the coarse search; the peak is then refined with a parabola.
const STEP: f32 = 0.000_4;
/// Edges nearer the centre than this (fraction of the half diagonal) carry little CA.
const MIN_RADIUS: f32 = 0.3;
/// Strongest edges used, and the fewest that make an estimate trustworthy.
const MAX_POINTS: usize = 8_000;
const MIN_POINTS: usize = 300;
/// Weakest radial green step (normalized sensor units over two pixels) counted as an edge.
const MIN_EDGE: f32 = 0.02;
/// Values at or above this are treated as clipped; clipped edges have no usable color.
const CLIP: f32 = 0.9;
/// Lowest correlation at the best scale for the result to be used.
const MIN_CORRELATION: f32 = 0.5;

/// One color of the Bayer mosaic as a half-resolution plane, read straight from the frame.
struct Plane<'a> {
    frame: &'a RawFrame,
    /// Positions of this color inside the 2x2 tile, as (x, y); green has two.
    sites: Vec<(u32, u32)>,
    /// Where the plane's samples sit inside the tile (their centroid), in pixels.
    offset: (f32, f32),
}

impl<'a> Plane<'a> {
    fn new(frame: &'a RawFrame, color: u8) -> Self {
        let sites: Vec<(u32, u32)> = [(0, 0), (1, 0), (0, 1), (1, 1)]
            .into_iter()
            .filter(|&(x, y)| frame.color_at(x, y) == color)
            .collect();
        let n = sites.len().max(1) as f32;
        let offset = (
            sites.iter().map(|s| s.0 as f32).sum::<f32>() / n,
            sites.iter().map(|s| s.1 as f32).sum::<f32>() / n,
        );
        Self { frame, sites, offset }
    }

    /// Normalized value of tile (tx, ty), averaged over this color's sites.
    fn tile(&self, tx: u32, ty: u32) -> f32 {
        let f = self.frame;
        let sum: f32 = self
            .sites
            .iter()
            .map(|&(sx, sy)| {
                let (x, y) = (2 * tx + sx, 2 * ty + sy);
                let black = f.black_at(x, y);
                ((f.data[(y * f.width + x) as usize] as f32 - black) / (f.white - black)).max(0.0)
            })
            .sum();
        sum / self.sites.len().max(1) as f32
    }

    /// Bilinear value at pixel coordinate (x, y) (pixel centres at +0.5), clamped at the edges.
    fn at(&self, x: f32, y: f32) -> f32 {
        let (tw, th) = (self.frame.width / 2, self.frame.height / 2);
        let tx = (x - 0.5 - self.offset.0) / 2.0;
        let ty = (y - 0.5 - self.offset.1) / 2.0;
        let (x0, y0) = (tx.floor(), ty.floor());
        let (fx, fy) = (tx - x0, ty - y0);
        let cx = |v: f32| (v.max(0.0) as u32).min(tw - 1);
        let cy = |v: f32| (v.max(0.0) as u32).min(th - 1);
        let (a, b) = (cx(x0), cx(x0 + 1.0));
        let (c, d) = (cy(y0), cy(y0 + 1.0));
        let top = self.tile(a, c) + (self.tile(b, c) - self.tile(a, c)) * fx;
        let bottom = self.tile(a, d) + (self.tile(b, d) - self.tile(a, d)) * fx;
        top + (bottom - top) * fy
    }

    /// Step along the unit direction `u` across (x, y): value 2 px ahead minus 2 px behind.
    fn step(&self, x: f32, y: f32, u: (f32, f32)) -> f32 {
        self.at(x + 2.0 * u.0, y + 2.0 * u.1) - self.at(x - 2.0 * u.0, y - 2.0 * u.1)
    }
}

/// An edge used for the fit: its position relative to the centre, radial direction, and green's
/// radial step there.
struct Edge {
    d: (f32, f32),
    u: (f32, f32),
    green: f32,
}

/// Radius factors for red and blue that line them up with green: an output pixel at radius `r`
/// should read red at `r * k[0]` and blue at `r * k[1]`. `None` when the photo has too few clear
/// edges to tell; a channel whose fit is unclear gets 1.
pub fn estimate_lateral_ca(frame: &RawFrame) -> Option<[f32; 2]> {
    // Measured on the mosaic. A linear DNG was interpolated (and usually corrected) by the
    // program that wrote it, so it gets no measurement.
    if frame.layout != crate::decode::SensorLayout::Bayer
        || frame.width < 64
        || frame.height < 64
        || frame.data.len() < (frame.width * frame.height) as usize
    {
        return None;
    }
    let planes = [0u8, 1, 2].map(|c| Plane::new(frame, c));
    if planes.iter().any(|p| p.sites.is_empty()) {
        return None;
    }
    let centre = (frame.width as f32 / 2.0, frame.height as f32 / 2.0);
    let half_diag = centre.0.hypot(centre.1);

    // Candidate edges on a sparse grid of tiles, away from the border.
    let (tw, th) = (frame.width / 2, frame.height / 2);
    let mut edges: Vec<Edge> = (4..th - 4)
        .into_par_iter()
        .step_by(GRID)
        .flat_map_iter(|ty| {
            let planes = &planes;
            (4..tw - 4).step_by(GRID).filter_map(move |tx| {
                let (x, y) = (2.0 * tx as f32 + 1.0, 2.0 * ty as f32 + 1.0);
                let d = (x - centre.0, y - centre.1);
                let len = d.0.hypot(d.1);
                if len / half_diag < MIN_RADIUS {
                    return None;
                }
                if planes.iter().any(|p| p.at(x, y) >= CLIP) {
                    return None;
                }
                let u = (d.0 / len, d.1 / len);
                let green = planes[1].step(x, y, u);
                (green.abs() >= MIN_EDGE).then_some(Edge { d, u, green })
            })
        })
        .collect();
    if edges.len() < MIN_POINTS {
        return None;
    }
    if edges.len() > MAX_POINTS {
        edges.select_nth_unstable_by(MAX_POINTS, |a, b| b.green.abs().total_cmp(&a.green.abs()));
        edges.truncate(MAX_POINTS);
    }
    let fit = |plane: &Plane| fit_scale(plane, &edges, centre);
    let k = [fit(&planes[0]), fit(&planes[2])];
    k.iter()
        .any(Option::is_some)
        .then(|| k.map(|s| 1.0 + s.unwrap_or(0.0)))
}

/// The scale `s` at which `plane`, read at `centre + d * (1 + s)`, best matches green's edges.
fn fit_scale(plane: &Plane, edges: &[Edge], centre: (f32, f32)) -> Option<f32> {
    let steps = (MAX_SCALE / STEP).round() as i32;
    let green_energy: f32 = edges.iter().map(|e| e.green * e.green).sum();
    let scores: Vec<f32> = (-steps..=steps)
        .into_par_iter()
        .map(|i| {
            let s = 1.0 + i as f32 * STEP;
            let (mut dot, mut energy) = (0.0f32, 0.0f32);
            for e in edges {
                let a = plane.step(centre.0 + e.d.0 * s, centre.1 + e.d.1 * s, e.u);
                dot += a * e.green;
                energy += a * a;
            }
            dot / (energy * green_energy).sqrt().max(1e-12)
        })
        .collect();
    let best = (0..scores.len()).max_by(|&a, &b| scores[a].total_cmp(&scores[b]))?;
    if best == 0 || best == scores.len() - 1 || scores[best] < MIN_CORRELATION {
        return None;
    }
    let (l, m, r) = (scores[best - 1], scores[best], scores[best + 1]);
    let curvature = l - 2.0 * m + r;
    let offset = if curvature < 0.0 {
        0.5 * (l - r) / curvature
    } else {
        0.0
    };
    Some((best as i32 - steps) as f32 * STEP + offset.clamp(-0.5, 0.5) * STEP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synthetic::{flat_frame, pattern_frame};

    /// A smooth checker of blobs whose red and blue images are scaled about the centre by
    /// `1 + s_red` and `1 + s_blue`, as lateral CA would draw them.
    fn fringed(w: u32, h: u32, s_red: f32, s_blue: f32) -> RawFrame {
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let scene = |x: f32, y: f32| {
            let v = (x / 9.0).sin() * (y / 11.0).sin();
            0.45 + 0.35 * (4.0 * v).tanh()
        };
        pattern_frame(w, h, |x, y| {
            let (px, py) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            let at = |s: f32| scene(cx + px / (1.0 + s), cy + py / (1.0 + s));
            [0.9 * at(s_red), at(0.0), 0.8 * at(s_blue)]
        })
    }

    #[test]
    fn finds_red_and_blue_scales() {
        let k = estimate_lateral_ca(&fringed(1024, 768, 0.0015, -0.001)).expect("estimate");
        assert!((k[0] - 1.0015).abs() < 2e-4, "red {k:?}");
        assert!((k[1] - 0.999).abs() < 2e-4, "blue {k:?}");
    }

    #[test]
    fn aligned_channels_need_no_correction() {
        let k = estimate_lateral_ca(&fringed(768, 512, 0.0, 0.0)).expect("estimate");
        assert!(k.iter().all(|v| (v - 1.0).abs() < 1.5e-4), "{k:?}");
    }

    #[test]
    fn flat_or_tiny_frames_give_no_estimate() {
        assert_eq!(estimate_lateral_ca(&flat_frame(256, 256, [0.3, 0.4, 0.5])), None);
        assert_eq!(estimate_lateral_ca(&flat_frame(16, 16, [0.3, 0.4, 0.5])), None);
        let mut meta = flat_frame(256, 256, [0.3, 0.4, 0.5]);
        meta.data.clear();
        assert_eq!(estimate_lateral_ca(&meta), None);
    }
}
