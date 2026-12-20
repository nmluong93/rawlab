//! Panorama: overlapping frames shot by turning the camera become one wide photo.
//!
//! Each frame is projected onto a cylinder around the camera (so a turn becomes a plain shift),
//! neighbours are lined up by a translation found coarse to fine (normalized cross-correlation
//! on small brightness images), their exposures are matched on the overlap, and the frames are
//! blended with weights that fade towards each frame's edges. The result is cropped to the
//! rectangle every row and column of it covers, and returned as linear camera RGB.
//!
//! Frames are joined in the order given (the order they were shot), each to the one before.
//! The cylinder's radius is the lens's focal length in pixels; without a known focal length,
//! the frame's width is used (about a 50 degree view).

mod crop;
mod place;
mod projection;

use rayon::prelude::*;

use self::crop::{covered_rect, fit_within};
use self::place::{offset, overlap_ratio};
use self::projection::{Cylinder, sample};
use super::MergeError;
use crate::decode::{Orientation, RawFrame, SensorLayout};
use crate::develop::{Demosaic, demosaic};

/// Linear camera RGB, row-major.
#[derive(Debug, Clone)]
pub(crate) struct Image {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<[f32; 3]>,
}

/// The stitched frame, three samples per pixel.
#[derive(Debug)]
pub struct Panorama {
    pub frame: RawFrame,
}

/// How the frames were placed: each one's offset on the canvas, and the crop of the canvas.
/// Only tests read it; the app needs just the picture.
#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Layout {
    pub positions: Vec<(i32, i32)>,
    /// (x, y, width, height) of the canvas that was kept.
    pub crop: (usize, usize, usize, usize),
}

/// Stitch `frames`, shot in order, into one panorama. `focal_px` is the lens's focal length in
/// sensor pixels, if known. The result is scaled down to fit `max_side` (the largest image the
/// GPU can develop), so it can always be opened.
pub fn stitch(frames: &[RawFrame], focal_px: Option<f32>, max_side: u32) -> Result<Panorama, MergeError> {
    super::check_alike(frames)?;
    let first = &frames[0];
    let images: Vec<Image> = frames
        .iter()
        .map(|f| Image {
            w: f.width as usize,
            h: f.height as usize,
            rgb: demosaic(f, Demosaic::GradientCorrected),
        })
        .collect();
    let along_x = pans_along_x(first.orientation);
    let focal = focal_px
        .filter(|f| *f > 1.0)
        .unwrap_or(first.width.max(first.height) as f32);
    let (image, _) = stitch_images(&images, focal, along_x)?;
    drop(images);
    let image = fit_within(image, max_side.max(1) as usize);
    let data = image
        .rgb
        .iter()
        .flat_map(|px| px.map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16))
        .collect();
    Ok(Panorama {
        frame: RawFrame {
            make: first.make.clone(),
            model: first.model.clone(),
            width: image.w as u32,
            height: image.h as u32,
            layout: SensorLayout::Rgb,
            cfa: [0, 1, 1, 2],
            black: [0.0; 4],
            white: 65535.0,
            as_shot_wb: first.as_shot_wb,
            xyz_to_cam: first.xyz_to_cam,
            orientation: first.orientation,
            lens: Default::default(),
            camera_profiles: Vec::new(),
            data,
        },
    })
}

/// A camera turned left to right moves along the sensor's x axis, unless the photo is shown
/// turned a quarter (shot in portrait).
fn pans_along_x(o: Orientation) -> bool {
    !matches!(
        o,
        Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Transpose | Orientation::Transverse
    )
}

/// Stitch demosaiced images shot in order. Returns the panorama and how it was laid out.
pub(crate) fn stitch_images(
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

#[cfg(test)]
mod tests;
