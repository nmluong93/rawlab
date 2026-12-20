//! Exposure-independent alignment of bracketed or overlapping frames: a translation found with
//! median threshold bitmaps (Ward 2003), coarse to fine. Each level compares which pixels are
//! brighter than the image's median, so frames shot at different exposures still line up.

use crate::decode::RawFrame;

/// A grey image, row-major.
#[derive(Debug, Clone)]
pub(crate) struct Plane {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

impl Plane {
    /// Linear brightness of `frame` at half size: one value per 2x2 cell, black removed,
    /// 0..1 of the sensor's range.
    pub fn of_frame(frame: &RawFrame) -> Self {
        let (fw, fh) = (frame.width as usize, frame.height as usize);
        let (w, h) = (fw / 2, fh / 2);
        let spp = frame.layout.samples();
        let mut v = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    for c in 0..spp {
                        sum += normalized(frame, 2 * x + dx, 2 * y + dy, c);
                    }
                }
                v.push(sum / (4 * spp) as f32);
            }
        }
        Self { w, h, v }
    }

    /// Half the size, each value the mean of a 2x2 block.
    fn halved(&self) -> Self {
        let (w, h) = (self.w / 2, self.h / 2);
        let at = |x: usize, y: usize| self.v[y * self.w + x];
        let v = (0..w * h)
            .map(|i| {
                let (x, y) = (2 * (i % w), 2 * (i / w));
                (at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) / 4.0
            })
            .collect();
        Self { w, h, v }
    }

    fn median(&self) -> f32 {
        let mut s = self.v.clone();
        let mid = s.len() / 2;
        *s.select_nth_unstable_by(mid, f32::total_cmp).1
    }
}

/// Sample `c` at (x, y) of a frame, black removed, as a share of the sensor's range.
pub(crate) fn normalized(frame: &RawFrame, x: usize, y: usize, c: usize) -> f32 {
    let w = frame.width as usize;
    let spp = frame.layout.samples();
    let raw = frame.data[(y * w + x) * spp + c] as f32;
    let black = match frame.layout {
        crate::decode::SensorLayout::Bayer => frame.black[(y % 2) * 2 + x % 2],
        crate::decode::SensorLayout::Rgb => frame.black[c],
    };
    (raw - black) / (frame.white - black)
}

/// Bits above the median, and bits far enough from it to count (noise near the median is left
/// out).
fn bitmaps(p: &Plane) -> (Vec<bool>, Vec<bool>) {
    let m = p.median();
    let band = (m * 0.1).max(1e-4);
    let above = p.v.iter().map(|&v| v > m).collect();
    let counts = p.v.iter().map(|&v| (v - m).abs() > band).collect();
    (above, counts)
}
/// The share of compared pixels that disagree when `b` is moved by (dx, dy) against `a`. A
/// share, not a count, so a shift that only shrinks the overlap does not look better.
/// Pixels that disagree when `b` is moved by (dx, dy) against `a`.
fn mismatch(
    a: &(Vec<bool>, Vec<bool>),
    b: &(Vec<bool>, Vec<bool>),
    w: usize,
    h: usize,
    dx: i32,
    dy: i32,
) -> f64 {
    let (mut n, mut compared) = (0usize, 0usize);
    for y in 0..h as i32 {
        let sy = y + dy;
        if sy < 0 || sy >= h as i32 {
            continue;
        }
        for x in 0..w as i32 {
            let sx = x + dx;
            if sx < 0 || sx >= w as i32 {
                continue;
            }
            let (i, j) = ((y * w as i32 + x) as usize, (sy * w as i32 + sx) as usize);
            if a.1[i] && b.1[j] {
                compared += 1;
                if a.0[i] != b.0[j] {
                    n += 1;
                }
            }
        }
    }
    if compared == 0 {
        1.0
    } else {
        n as f64 / compared as f64
    }
}

/// The shift (dx, dy) in `plane` pixels that best lines `moving` up with `reference`: the pixel
/// at (x, y) of the reference shows the same scene as (x + dx, y + dy) of `moving`. Searches up
/// to about `max_shift` pixels.
pub(crate) fn translation(reference: &Plane, moving: &Plane, max_shift: usize) -> (i32, i32) {
    let mut levels = vec![(reference.clone(), moving.clone())];
    while levels.len() < 12 {
        let (a, b) = levels.last().unwrap();
        if a.w < 32 || a.h < 32 || (max_shift >> (levels.len() - 1)) < 2 {
            break;
        }
        levels.push((a.halved(), b.halved()));
    }
    let mut shift = (0i32, 0i32);
    for (a, b) in levels.iter().rev() {
        let (w, h) = (a.w.min(b.w), a.h.min(b.h));
        let crop = |p: &Plane| Plane {
            w,
            h,
            v: (0..w * h).map(|i| p.v[(i / w) * p.w + i % w]).collect(),
        };
        let (ba, bb) = (bitmaps(&crop(a)), bitmaps(&crop(b)));
        let (cx, cy) = (shift.0 * 2, shift.1 * 2);
        // The carried-over shift wins ties, so a flat level does not push it around.
        let mut best = (mismatch(&ba, &bb, w, h, cx, cy), (cx, cy));
        // Three pixels either way: a coarse level can be off by a pixel or so, doubled here.
        for dy in -3..=3 {
            for dx in -3..=3 {
                let n = mismatch(&ba, &bb, w, h, cx + dx, cy + dy);
                if n < best.0 - 1e-9 {
                    best = (n, (cx + dx, cy + dy));
                }
            }
        }
        shift = best.1;
    }
    shift
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A textured scene, seen through a window starting at (ox, oy), scaled by `gain`.
    fn view(ox: usize, oy: usize, w: usize, h: usize, gain: f32) -> Plane {
        // Smooth shapes plus fine texture, as a real photo has.
        let scene = |x: usize, y: usize| {
            let grain = ((x * 7919 + y * 104_729) % 251) as f32 / 251.0;
            let (x, y) = (x as f32, y as f32);
            0.3 + 0.2 * (x * 0.11).sin() * (y * 0.07).cos()
                + 0.15 * ((x + 2.0 * y) * 0.031).sin()
                + 0.1 * grain
        };
        Plane {
            w,
            h,
            v: (0..w * h).map(|i| scene(ox + i % w, oy + i / w) * gain).collect(),
        }
    }

    #[test]
    fn a_shift_between_exposures_is_found() {
        let reference = view(40, 30, 256, 192, 0.25);
        let moving = view(40 - 13, 30 + 7, 256, 192, 1.0);
        // The reference's (x, y) is the moving view's (x + 13, y - 7).
        assert_eq!(translation(&reference, &moving, 32), (13, -7));
    }

    #[test]
    fn identical_frames_need_no_shift() {
        let p = view(0, 0, 128, 96, 1.0);
        assert_eq!(translation(&p, &p, 16), (0, 0));
    }
}
