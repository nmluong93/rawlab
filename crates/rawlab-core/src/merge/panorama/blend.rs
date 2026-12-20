//! Laying the frames on one canvas: placing each against the one before, matching its
//! exposure, blending with weights that fade to frame edges, and cropping to what is covered.

use rayon::prelude::*;

use super::Image;
use super::crop::covered_rect;
use super::place::{offset, overlap_ratio};
use super::projection::{Cylinder, sample};
use crate::merge::MergeError;

/// How the frames were placed: each one's offset on the canvas, and the crop of the canvas.
/// Only tests read it; the app needs just the picture.
#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct Layout {
    pub(super) positions: Vec<(i32, i32)>,
    /// (x, y, width, height) of the canvas that was kept.
    pub(super) crop: (usize, usize, usize, usize),
}

/// Stitch demosaiced images shot in order. Returns the panorama and how it was laid out.
pub(super) fn stitch_images(
    images: &[Image],
    focal: f32,
    along_x: bool,
) -> Result<(Image, Layout), MergeError> {
    let first = &images[0];
    let cyl = Cylinder {
        w: first.w as f32,
        h: first.h as f32,
        f: focal,
        along_x,
    };
    let (pw, ph) = cyl.size();
    let mut positions = vec![(0i32, 0i32)];
    let mut gains = vec![1.0f32];
    for pair in images.windows(2) {
        let d = offset(&pair[0], &pair[1], &cyl)?;
        let last = *positions.last().expect("first position");
        positions.push((last.0 + d.0, last.1 + d.1));
        let g = *gains.last().expect("first gain");
        gains.push(g * overlap_ratio(&pair[0], &pair[1], &cyl, d));
    }
    let min_x = positions.iter().map(|p| p.0).min().unwrap_or(0);
    let min_y = positions.iter().map(|p| p.1).min().unwrap_or(0);
    for p in &mut positions {
        *p = (p.0 - min_x, p.1 - min_y);
    }
    let cw = positions.iter().map(|p| p.0 as usize).max().unwrap_or(0) + pw;
    let ch = positions.iter().map(|p| p.1 as usize).max().unwrap_or(0) + ph;

    // Accumulate weighted colour and weight, one frame at a time.
    let mut acc = vec![[0.0f32; 4]; cw * ch];
    for ((img, &(px, py)), &gain) in images.iter().zip(&positions).zip(&gains) {
        acc.par_chunks_mut(cw).enumerate().for_each(|(y, row)| {
            let v = y as i32 - py;
            if v < 0 || v >= ph as i32 {
                return;
            }
            for (x, a) in row.iter_mut().enumerate() {
                let u = x as i32 - px;
                if u < 0 || u >= pw as i32 {
                    continue;
                }
                let (sx, sy) = cyl.source(u as f32, v as f32);
                let Some(rgb) = sample(img, sx, sy) else { continue };
                // Fade to the frame's edges.
                let edge = (sx.min(img.w as f32 - 1.0 - sx) / img.w as f32)
                    .min(sy.min(img.h as f32 - 1.0 - sy) / img.h as f32)
                    .max(0.0)
                    + 1e-4;
                for c in 0..3 {
                    a[c] += rgb[c] * gain * edge;
                }
                a[3] += edge;
            }
        });
    }
    let crop = covered_rect(&acc, cw, ch);
    let (x0, y0, w, h) = crop;
    let rgb = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let a = acc[(y0 + i / w) * cw + x0 + i % w];
            if a[3] > 0.0 {
                [a[0] / a[3], a[1] / a[3], a[2] / a[3]]
            } else {
                [0.0; 3]
            }
        })
        .collect();
    Ok((Image { w, h, rgb }, Layout { positions, crop }))
}
