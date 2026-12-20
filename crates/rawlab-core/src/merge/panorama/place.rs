//! Placing neighbouring frames: a coarse-to-fine search for the shift with the best
//! normalized cross-correlation, and the exposure difference on their overlap.

use rayon::prelude::*;

use super::Image;
use super::projection::{Cylinder, sample};
use crate::merge::MergeError;

/// Smallest share of a frame that must overlap its neighbour.
const MIN_OVERLAP: f32 = 0.1;
/// Width of the smallest search image.
const COARSE_WIDTH: usize = 96;

/// A grey search image of a projected frame; `None` marks pixels outside the frame.
#[derive(Debug, Clone)]
struct Grey {
    w: usize,
    h: usize,
    v: Vec<Option<f32>>,
}

impl Grey {
    /// The projected frame at `scale` of full size, as log brightness.
    fn projected(img: &Image, cyl: &Cylinder, scale: f32) -> Self {
        let (pw, ph) = cyl.size();
        let (w, h) = (((pw as f32) * scale) as usize, ((ph as f32) * scale) as usize);
        let v = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (u, v) = ((i % w) as f32 / scale, (i / w) as f32 / scale);
                let (x, y) = cyl.source(u, v);
                sample(img, x, y).map(|p| ((p[0] + p[1] + p[2]) / 3.0 + 1e-3).ln())
            })
            .collect();
        Self { w, h, v }
    }

    /// Normalized cross-correlation of the overlap when `b` sits at offset `d` from `self`
    /// (b's pixel (x, y) lands on self's (x + d.0, y + d.1)), or `None` if they overlap too
    /// little.
    fn ncc(&self, b: &Grey, d: (i32, i32)) -> Option<f32> {
        let (mut n, mut sa, mut sb, mut saa, mut sbb, mut sab) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
        for y in 0..b.h as i32 {
            let ay = y + d.1;
            if ay < 0 || ay >= self.h as i32 {
                continue;
            }
            for x in 0..b.w as i32 {
                let ax = x + d.0;
                if ax < 0 || ax >= self.w as i32 {
                    continue;
                }
                let (Some(va), Some(vb)) = (
                    self.v[(ay as usize) * self.w + ax as usize],
                    b.v[(y as usize) * b.w + x as usize],
                ) else {
                    continue;
                };
                let (va, vb) = (va as f64, vb as f64);
                n += 1.0;
                sa += va;
                sb += vb;
                saa += va * va;
                sbb += vb * vb;
                sab += va * vb;
            }
        }
        if n < (b.w * b.h) as f64 * MIN_OVERLAP as f64 {
            return None;
        }
        let cov = sab - sa * sb / n;
        let var = (saa - sa * sa / n) * (sbb - sb * sb / n);
        (var > 1e-12).then(|| (cov / var.sqrt()) as f32)
    }
}

/// Where `b` sits relative to `a` (both projected), in full-size pixels.
pub(super) fn offset(a: &Image, b: &Image, cyl: &Cylinder) -> Result<(i32, i32), MergeError> {
    let (pw, _) = cyl.size();
    let mut scales = vec![];
    let mut s = 1.0f32;
    // Search images from about COARSE_WIDTH wide up to half size.
    while (pw as f32 * s) > COARSE_WIDTH as f32 {
        s /= 2.0;
        scales.push(s);
    }
    scales.reverse();
    let Some(&coarse) = scales.first() else {
        return Err(MergeError::Mismatch(
            "the photos are too small for a panorama".into(),
        ));
    };
    let (ga, gb) = (Grey::projected(a, cyl, coarse), Grey::projected(b, cyl, coarse));
    // Every offset with enough overlap at the coarsest level.
    let candidates: Vec<(i32, i32)> = (-(ga.h as i32)..=ga.h as i32)
        .flat_map(|dy| (-(ga.w as i32)..=ga.w as i32).map(move |dx| (dx, dy)))
        .collect();
    let best = candidates
        .par_iter()
        .filter_map(|&d| ga.ncc(&gb, d).map(|c| (c, d)))
        .max_by(|x, y| x.0.total_cmp(&y.0));
    let Some((score, mut d)) = best else {
        return Err(MergeError::Mismatch(
            "two neighbouring photos do not overlap".into(),
        ));
    };
    if score < 0.5 {
        return Err(MergeError::Mismatch(
            "two neighbouring photos do not overlap".into(),
        ));
    }
    for &s in &scales[1..] {
        let (ga, gb) = (Grey::projected(a, cyl, s), Grey::projected(b, cyl, s));
        let centre = (d.0 * 2, d.1 * 2);
        let mut best = (f32::NEG_INFINITY, centre);
        for dy in -2..=2 {
            for dx in -2..=2 {
                let c = (centre.0 + dx, centre.1 + dy);
                if let Some(score) = ga.ncc(&gb, c)
                    && score > best.0
                {
                    best = (score, c);
                }
            }
        }
        d = best.1;
    }
    let last = *scales.last().expect("one scale at least");
    let k = (1.0 / last).round() as i32;
    Ok((d.0 * k, d.1 * k))
}

/// Brightness of `b` against `a` on their overlap, as the gain that matches `b` to `a`.
pub(super) fn overlap_ratio(a: &Image, b: &Image, cyl: &Cylinder, d: (i32, i32)) -> f32 {
    let (pw, ph) = cyl.size();
    let (mut sa, mut sb) = (0f64, 0f64);
    for v in (0..ph as i32).step_by(4) {
        for u in (0..pw as i32).step_by(4) {
            let (ua, va) = (u + d.0, v + d.1);
            if ua < 0 || va < 0 || ua >= pw as i32 || va >= ph as i32 {
                continue;
            }
            let (xa, ya) = cyl.source(ua as f32, va as f32);
            let (xb, yb) = cyl.source(u as f32, v as f32);
            if let (Some(pa), Some(pb)) = (sample(a, xa, ya), sample(b, xb, yb)) {
                let (la, lb) = (pa.iter().sum::<f32>(), pb.iter().sum::<f32>());
                // Clipped areas say nothing about exposure.
                if la < 2.7 && lb < 2.7 {
                    sa += la as f64;
                    sb += lb as f64;
                }
            }
        }
    }
    if sa > 0.0 && sb > 0.0 {
        (sa / sb) as f32
    } else {
        1.0
    }
}
