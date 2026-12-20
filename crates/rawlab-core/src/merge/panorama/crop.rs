//! The panorama's final shape: cropped to what the frames cover, and scaled to fit the largest
//! image the GPU can develop.

use rayon::prelude::*;

use super::Image;

/// `img` scaled down (each output pixel the mean of the source pixels it covers) so neither
/// side passes `max_side`; unchanged if it already fits.
pub(super) fn fit_within(img: Image, max_side: usize) -> Image {
    let long = img.w.max(img.h);
    if long <= max_side {
        return img;
    }
    let scale = max_side as f64 / long as f64;
    let w = ((img.w as f64 * scale).floor() as usize).clamp(1, max_side);
    let h = ((img.h as f64 * scale).floor() as usize).clamp(1, max_side);
    let rgb = (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % w, i / w);
            let (x0, x1) = (x * img.w / w, ((x + 1) * img.w / w).max(x * img.w / w + 1));
            let (y0, y1) = (y * img.h / h, ((y + 1) * img.h / h).max(y * img.h / h + 1));
            let mut sum = [0.0f32; 3];
            for sy in y0..y1.min(img.h) {
                for sx in x0..x1.min(img.w) {
                    let p = img.rgb[sy * img.w + sx];
                    sum = [sum[0] + p[0], sum[1] + p[1], sum[2] + p[2]];
                }
            }
            let n = ((y1.min(img.h) - y0) * (x1.min(img.w) - x0)) as f32;
            sum.map(|v| v / n)
        })
        .collect();
    Image { w, h, rgb }
}

/// The largest rectangle whose every row and column the frames cover: rows covered across
/// the whole width of covered columns, columns covered down the whole height of covered rows.
pub(super) fn covered_rect(acc: &[[f32; 4]], w: usize, h: usize) -> (usize, usize, usize, usize) {
    let covered = |x: usize, y: usize| acc[y * w + x][3] > 0.0;
    let mid_row = h / 2;
    let cols: Vec<usize> = (0..w).filter(|&x| covered(x, mid_row)).collect();
    let (Some(&x0), Some(&x1)) = (cols.first(), cols.last()) else {
        return (0, 0, w, h);
    };
    let top = (x0..=x1)
        .map(|x| (0..h).find(|&y| covered(x, y)).unwrap_or(0))
        .max()
        .unwrap_or(0);
    let bottom = (x0..=x1)
        .map(|x| (0..h).rev().find(|&y| covered(x, y)).unwrap_or(h - 1))
        .min()
        .unwrap_or(h - 1);
    if bottom <= top {
        return (0, 0, w, h);
    }
    (x0, top, x1 - x0 + 1, bottom - top + 1)
}
