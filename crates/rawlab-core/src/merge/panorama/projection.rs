//! The cylinder a turning camera's frames are projected onto, and sampling a frame.

use super::Image;

/// The cylinder projection for frames of `w` x `h` and radius `f`, turning along x (or y).
#[derive(Debug, Clone, Copy)]
pub(super) struct Cylinder {
    pub(super) w: f32,
    pub(super) h: f32,
    pub(super) f: f32,
    pub(super) along_x: bool,
}

impl Cylinder {
    /// Size of a projected frame.
    pub(super) fn size(&self) -> (usize, usize) {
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
    pub(super) fn source(&self, u: f32, v: f32) -> (f32, f32) {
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
pub(super) fn sample(img: &Image, x: f32, y: f32) -> Option<[f32; 3]> {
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
