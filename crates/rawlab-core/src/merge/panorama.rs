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

use rayon::prelude::*;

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

/// Smallest share of a frame that must overlap its neighbour.
const MIN_OVERLAP: f32 = 0.1;
/// Width of the smallest search image.
const COARSE_WIDTH: usize = 96;

/// Stitch `frames`, shot in order, into one panorama. `focal_px` is the lens's focal length in
/// sensor pixels, if known.
pub fn stitch(frames: &[RawFrame], focal_px: Option<f32>) -> Result<Panorama, MergeError> {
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

/// The cylinder projection for frames of `w` x `h` and radius `f`, turning along x (or y).
#[derive(Debug, Clone, Copy)]
struct Cylinder {
    w: f32,
    h: f32,
    f: f32,
    along_x: bool,
}

impl Cylinder {
    /// Size of a projected frame.
    fn size(&self) -> (usize, usize) {
        let (pan, other) = if self.along_x {
            (self.w, self.h)
        } else {
            (self.h, self.w)
        };
        let pan = 2.0 * self.f * (pan / (2.0 * self.f)).atan();
        let (a, b) = (pan.ceil() as usize, other as usize);
        if self.along_x { (a, b) } else { (b, a) }
    }

    /// The frame pixel shown at (u, v) of the projected frame.
    fn source(&self, u: f32, v: f32) -> (f32, f32) {
        let (pw, ph) = self.size();
        let (u, v, pw, ph, w, h) = if self.along_x {
            (u, v, pw as f32, ph as f32, self.w, self.h)
        } else {
            (v, u, ph as f32, pw as f32, self.h, self.w)
        };
        let theta = (u - pw / 2.0) / self.f;
        let a = self.f * theta.tan() + w / 2.0;
        let b = (v - ph / 2.0) / theta.cos() + h / 2.0;
        if self.along_x { (a, b) } else { (b, a) }
    }
}

/// Bilinear sample of `img`, or `None` outside it.
fn sample(img: &Image, x: f32, y: f32) -> Option<[f32; 3]> {
    if !(x >= 0.0 && y >= 0.0 && x <= (img.w - 1) as f32 && y <= (img.h - 1) as f32) {
        return None;
    }
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let at = |x: usize, y: usize| img.rgb[y * img.w + x];
    let mut out = [0.0; 3];
    for (c, o) in out.iter_mut().enumerate() {
        let top = at(x0, y0)[c] * (1.0 - fx) + at(x1, y0)[c] * fx;
        let bottom = at(x0, y1)[c] * (1.0 - fx) + at(x1, y1)[c] * fx;
        *o = top * (1.0 - fy) + bottom * fy;
    }
    Some(out)
}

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
fn offset(a: &Image, b: &Image, cyl: &Cylinder) -> Result<(i32, i32), MergeError> {
    let (pw, _) = cyl.size();
    let mut scales = vec![];
    let mut s = 1.0f32;
    // Search images from about COARSE_WIDTH wide up to half size.
    while (pw as f32 * s) > COARSE_WIDTH as f32 {
        s /= 2.0;
        scales.push(s);
    }
    scales.reverse();
    let coarse = scales[0];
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

/// Brightness of `b` against `a` on their overlap, as the gain that matches `b` to `a`.
fn overlap_ratio(a: &Image, b: &Image, cyl: &Cylinder, d: (i32, i32)) -> f32 {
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

/// The largest rectangle whose every row and column the frames cover: rows covered across
/// the whole width of covered columns, columns covered down the whole height of covered rows.
fn covered_rect(acc: &[[f32; 4]], w: usize, h: usize) -> (usize, usize, usize, usize) {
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

#[cfg(test)]
mod tests {
    use super::*;

    const F: f32 = 200.0;
    const W: usize = 240;
    const H: usize = 160;

    /// A wide scene on the cylinder, in cylinder pixels: smooth value noise, which never
    /// repeats, so only the true overlap lines up.
    fn scene(a: f32, b: f32) -> [f32; 3] {
        let cell = |i: i64, j: i64| {
            let h = (i.wrapping_mul(73_856_093) ^ j.wrapping_mul(19_349_663)).rem_euclid(1000);
            h as f32 / 1000.0
        };
        let (ga, gb) = (a / 14.0, b / 14.0);
        let (i, j) = (ga.floor() as i64, gb.floor() as i64);
        let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
        let (fa, fb) = (smooth(ga - ga.floor()), smooth(gb - gb.floor()));
        let top = cell(i, j) * (1.0 - fa) + cell(i + 1, j) * fa;
        let bottom = cell(i, j + 1) * (1.0 - fa) + cell(i + 1, j + 1) * fa;
        let v = 0.2 + 0.4 * (top * (1.0 - fb) + bottom * fb);
        [v, v * 0.9, v * 0.7]
    }

    /// The frame a camera turned to `pan` (cylinder pixels) and raised by `rise` sees, at
    /// exposure `gain`.
    fn shot(pan: f32, rise: f32, gain: f32) -> Image {
        let rgb = (0..W * H)
            .map(|i| {
                let (x, y) = ((i % W) as f32 - W as f32 / 2.0, (i / W) as f32 - H as f32 / 2.0);
                let a = F * (x / F).atan();
                let b = F * y / (x * x + F * F).sqrt();
                scene(a + pan, b + rise).map(|v| v * gain)
            })
            .collect();
        Image { w: W, h: H, rgb }
    }

    #[test]
    fn turned_frames_are_placed_where_the_camera_pointed() {
        let shots = [shot(0.0, 0.0, 1.0), shot(110.0, 4.0, 1.0), shot(220.0, -2.0, 1.0)];
        let (pano, layout) = stitch_images(&shots, F, true).unwrap();
        let p = &layout.positions;
        let rel = |i: usize| (p[i].0 - p[0].0, p[i].1 - p[0].1);
        assert_eq!(rel(1), (110, 4));
        assert_eq!(rel(2), (220, -2));
        // Wider than one frame, and every kept pixel shows the scene.
        assert!(pano.w > 300, "{}", pano.w);
        let (pw, ph) = Cylinder {
            w: W as f32,
            h: H as f32,
            f: F,
            along_x: true,
        }
        .size();
        let (x0, y0, _, _) = layout.crop;
        let mut worst = 0.0f32;
        for y in (0..pano.h).step_by(3) {
            for x in (0..pano.w).step_by(3) {
                // Canvas pixel to cylinder coordinates of frame 0, whose centre is pan 0.
                let a = (x + x0) as f32 - p[0].0 as f32 - pw as f32 / 2.0;
                let b = (y + y0) as f32 - p[0].1 as f32 - ph as f32 / 2.0;
                let want = scene(a, b);
                let got = pano.rgb[y * pano.w + x];
                worst = worst.max((got[0] - want[0]).abs());
            }
        }
        assert!(worst < 0.03, "worst error {worst}");
    }

    #[test]
    fn a_darker_frame_is_matched_to_its_neighbour() {
        let shots = [shot(0.0, 0.0, 1.0), shot(120.0, 0.0, 0.5)];
        let (pano, _) = stitch_images(&shots, F, true).unwrap();
        // The right end comes from the darker frame alone, brought up to the first's level.
        let right = pano.rgb[(pano.h / 2) * pano.w + pano.w - 3];
        let left = pano.rgb[(pano.h / 2) * pano.w + 2];
        assert!(right[0] > 0.2 && left[0] > 0.2);
        let mean = |img: &Image| img.rgb.iter().map(|p| p[0]).sum::<f32>() / img.rgb.len() as f32;
        assert!((mean(&pano) - 0.4).abs() < 0.05, "{}", mean(&pano));
    }

    #[test]
    fn frames_that_do_not_overlap_are_refused() {
        let shots = [shot(0.0, 0.0, 1.0), shot(2000.0, 0.0, 1.0)];
        let flat = |img: &Image| Image {
            rgb: img.rgb.iter().map(|_| [0.5; 3]).collect(),
            ..img.clone()
        };
        assert!(stitch_images(&[shots[0].clone(), flat(&shots[1])], F, true).is_err());
    }

    #[test]
    fn portrait_frames_turn_along_the_sensor_y_axis() {
        assert!(pans_along_x(Orientation::Normal));
        assert!(!pans_along_x(Orientation::Rotate90));
        let cyl = Cylinder {
            w: 160.0,
            h: 240.0,
            f: F,
            along_x: false,
        };
        let (w, h) = cyl.size();
        assert_eq!(w, 160);
        assert!(h < 240);
        // The middle of the projection is the middle of the frame.
        let (x, y) = cyl.source(w as f32 / 2.0, h as f32 / 2.0);
        assert!((x - 80.0).abs() < 1e-3 && (y - 120.0).abs() < 1e-3);
    }
}
