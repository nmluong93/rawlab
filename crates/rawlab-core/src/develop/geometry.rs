//! Where each output pixel reads the upright photo: crop and straighten from the recipe, and
//! the visible window of a zoomed preview. Both are affine maps of 0..1 coordinates, so they
//! compose into one map the shader and the CPU pipeline apply per pixel.

use crate::recipe::Crop;

/// An affine map of 0..1 coordinates: `(x, y) = (row0 · (u, v, 1), row1 · (u, v, 1))`.
pub type Affine = [[f32; 3]; 2];

/// The map that changes nothing.
pub const IDENTITY: Affine = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

/// Apply `a` to `(u, v)`.
pub fn apply(a: &Affine, u: f32, v: f32) -> [f32; 2] {
    [
        a[0][0] * u + a[0][1] * v + a[0][2],
        a[1][0] * u + a[1][1] * v + a[1][2],
    ]
}

/// `outer ∘ inner`: apply `inner` first, then `outer`.
pub fn compose(outer: &Affine, inner: &Affine) -> Affine {
    std::array::from_fn(|r| {
        [
            outer[r][0] * inner[0][0] + outer[r][1] * inner[1][0],
            outer[r][0] * inner[0][1] + outer[r][1] * inner[1][1],
            outer[r][0] * inner[0][2] + outer[r][1] * inner[1][2] + outer[r][2],
        ]
    })
}

/// The map that undoes `a`, or `None` when `a` flattens the plane (never for a real crop).
pub fn invert(a: &Affine) -> Option<Affine> {
    let det = a[0][0] * a[1][1] - a[0][1] * a[1][0];
    if det.abs() < 1e-12 {
        return None;
    }
    let (i00, i01) = (a[1][1] / det, -a[0][1] / det);
    let (i10, i11) = (-a[1][0] / det, a[0][0] / det);
    Some([
        [i00, i01, -(i00 * a[0][2] + i01 * a[1][2])],
        [i10, i11, -(i10 * a[0][2] + i11 * a[1][2])],
    ])
}

/// True when `uv` lies on the photo (with a hair of slack for rounding at the borders).
/// Pixels off the photo, which only a straightened crop being edited can show, render black.
pub fn on_photo(uv: [f32; 2]) -> bool {
    const SLACK: f32 = 1e-4;
    (-SLACK..=1.0 + SLACK).contains(&uv[0]) && (-SLACK..=1.0 + SLACK).contains(&uv[1])
}

/// Output 0..1 (inside the crop) to upright-photo 0..1, for a photo of `display` pixels.
/// The crop rectangle lives on the straightened canvas; a canvas point maps back to the photo
/// by turning it by `-angle` about the centre (in pixels, so the turn is not skewed).
pub fn crop_to_display(crop: &Crop, display: (u32, u32)) -> Affine {
    let (w, h) = (display.0.max(1) as f32, display.1.max(1) as f32);
    let (s, c) = (-crop.angle).to_radians().sin_cos();
    let (cw, ch) = (crop.right - crop.left, crop.bottom - crop.top);
    // Canvas pixel q = (left*w + u*cw*w, top*h + v*ch*h); photo pixel = C + R(-angle)(q - C).
    // Photo uv = that / (w, h).
    let qx = [cw * w, 0.0, crop.left * w - w / 2.0];
    let qy = [0.0, ch * h, crop.top * h - h / 2.0];
    let x = [
        c * qx[0] - s * qy[0],
        c * qx[1] - s * qy[1],
        c * qx[2] - s * qy[2] + w / 2.0,
    ];
    let y = [
        s * qx[0] + c * qy[0],
        s * qx[1] + c * qy[1],
        s * qx[2] + c * qy[2] + h / 2.0,
    ];
    [x.map(|v| v / w), y.map(|v| v / h)]
}

/// Size in pixels of the cropped picture (full resolution export size).
pub fn crop_output_size(crop: &Crop, display: (u32, u32)) -> (u32, u32) {
    let w = ((crop.right - crop.left) * display.0 as f32).round() as u32;
    let h = ((crop.bottom - crop.top) * display.1 as f32).round() as u32;
    (w.max(1), h.max(1))
}

/// Map output 0..1 onto the part `[x0, y0, x1, y1]` (0..1 of the cropped picture) of a zoomed
/// preview.
pub fn window(rect: [f32; 4]) -> Affine {
    [
        [rect[2] - rect[0], 0.0, rect[0]],
        [0.0, rect[3] - rect[1], rect[1]],
    ]
}

/// True when every corner of `crop` lies on the photo once straightened.
pub fn crop_fits(crop: &Crop, display: (u32, u32)) -> bool {
    let a = crop_to_display(crop, display);
    [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
        .iter()
        .all(|&(u, v)| on_photo(apply(&a, u, v)))
}

/// `crop` shrunk about its centre (keeping its shape) until all of it lies on the photo, as
/// Lightroom's "Constrain to image" does after straightening. A centre off the photo is moved
/// to the photo's centre first.
pub fn constrain_crop(crop: &Crop, display: (u32, u32)) -> Crop {
    if crop_fits(crop, display) {
        return *crop;
    }
    let (hw, hh) = ((crop.right - crop.left) / 2.0, (crop.bottom - crop.top) / 2.0);
    let mut centre = ((crop.left + crop.right) / 2.0, (crop.top + crop.bottom) / 2.0);
    let scaled = |centre: (f32, f32), k: f32| Crop {
        left: centre.0 - hw * k,
        right: centre.0 + hw * k,
        top: centre.1 - hh * k,
        bottom: centre.1 + hh * k,
        angle: crop.angle,
    };
    if !crop_fits(&scaled(centre, 1e-3), display) {
        centre = (0.5, 0.5);
    }
    // Binary search for the largest scale that fits.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..30 {
        let mid = (lo + hi) / 2.0;
        if crop_fits(&scaled(centre, mid), display) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    scaled(centre, lo)
}

/// The largest centred crop with `aspect` (width / height in pixels; `None` keeps the photo's
/// shape) that fits the photo straightened by `angle` degrees.
pub fn largest_crop(angle: f32, aspect: Option<f32>, display: (u32, u32)) -> Crop {
    let (w, h) = (display.0.max(1) as f32, display.1.max(1) as f32);
    let aspect = aspect.unwrap_or(w / h);
    // Fit the aspect inside the canvas first, then shrink for the angle.
    let (cw, ch) = if aspect >= w / h {
        (1.0, w / aspect / h)
    } else {
        (aspect * h / w, 1.0)
    };
    let crop = Crop {
        left: 0.5 - cw / 2.0,
        right: 0.5 + cw / 2.0,
        top: 0.5 - ch / 2.0,
        bottom: 0.5 + ch / 2.0,
        angle,
    };
    constrain_crop(&crop, display)
}

/// How many photo pixels one output pixel spans along each output axis when the map `a`
/// renders into `target` pixels. The preview picks its mip level from the larger one.
pub fn pixel_footprint(a: &Affine, display: (u32, u32), target: (u32, u32)) -> f32 {
    let (w, h) = (display.0 as f32, display.1 as f32);
    let du = (a[0][0] * w).hypot(a[1][0] * h) / target.0.max(1) as f32;
    let dv = (a[0][1] * w).hypot(a[1][1] * h) / target.1.max(1) as f32;
    du.max(dv)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    #[test]
    fn full_crop_is_the_identity() {
        let a = crop_to_display(&Crop::default(), (600, 400));
        for (u, v) in [(0.0, 0.0), (0.3, 0.7), (1.0, 1.0)] {
            assert!(close(apply(&a, u, v), [u, v]));
        }
        assert_eq!(crop_output_size(&Crop::default(), (600, 400)), (600, 400));
    }

    #[test]
    fn crop_rectangle_maps_to_its_part_of_the_photo() {
        let crop = Crop {
            left: 0.25,
            top: 0.5,
            right: 0.75,
            bottom: 1.0,
            angle: 0.0,
        };
        let a = crop_to_display(&crop, (600, 400));
        assert!(close(apply(&a, 0.0, 0.0), [0.25, 0.5]));
        assert!(close(apply(&a, 1.0, 1.0), [0.75, 1.0]));
        assert_eq!(crop_output_size(&crop, (600, 400)), (300, 200));
    }

    #[test]
    fn straighten_turns_about_the_centre_in_pixels() {
        let crop = Crop {
            angle: 90.0,
            ..Default::default()
        };
        // Clamping is not applied here; 90 degrees makes the turn easy to check.
        let a = crop_to_display(&crop, (400, 400));
        assert!(close(apply(&a, 0.5, 0.5), [0.5, 0.5]));
        // Picture turned clockwise: the canvas's top-left shows the photo's bottom-left.
        assert!(close(apply(&a, 0.0, 0.0), [0.0, 1.0]));
        // On a wide photo the turn is in pixels: a small angle keeps lengths in pixels.
        let tilt = Crop {
            angle: 10.0,
            ..Default::default()
        };
        let a = crop_to_display(&tilt, (800, 400));
        let p0 = apply(&a, 0.0, 0.5);
        let p1 = apply(&a, 1.0, 0.5);
        let len = ((p1[0] - p0[0]) * 800.0).hypot((p1[1] - p0[1]) * 400.0);
        assert!((len - 800.0).abs() < 0.01, "{len}");
    }

    #[test]
    fn compose_applies_inner_first() {
        let zoom = window([0.5, 0.5, 1.0, 1.0]);
        let crop = crop_to_display(
            &Crop {
                left: 0.0,
                top: 0.0,
                right: 0.5,
                bottom: 0.5,
                angle: 0.0,
            },
            (100, 100),
        );
        let a = compose(&crop, &zoom);
        // Bottom-right quarter of the top-left quarter.
        assert!(close(apply(&a, 0.0, 0.0), [0.25, 0.25]));
        assert!(close(apply(&a, 1.0, 1.0), [0.5, 0.5]));
        assert_eq!(compose(&IDENTITY, &zoom), zoom);
    }

    #[test]
    fn constrained_crop_stays_on_the_photo() {
        let tilted = Crop {
            angle: 8.0,
            ..Default::default()
        };
        assert!(!crop_fits(&tilted, (600, 400)));
        let c = constrain_crop(&tilted, (600, 400));
        assert!(crop_fits(&c, (600, 400)));
        // Same shape and centre, just smaller, and not needlessly small.
        let aspect = |c: &Crop| (c.right - c.left) / (c.bottom - c.top);
        assert!((aspect(&c) - 1.0).abs() < 1e-3);
        assert!(((c.left + c.right) / 2.0 - 0.5).abs() < 1e-4);
        assert!(c.right - c.left > 0.7, "{c:?}");
        // A crop that already fits is left alone.
        let fits = Crop {
            left: 0.4,
            right: 0.6,
            top: 0.4,
            bottom: 0.6,
            angle: 8.0,
        };
        assert_eq!(constrain_crop(&fits, (600, 400)), fits);
    }

    #[test]
    fn largest_crop_keeps_the_asked_shape() {
        let c = largest_crop(0.0, Some(1.0), (600, 400));
        let (w, h) = crop_output_size(&c, (600, 400));
        assert!(w.abs_diff(h) <= 1 && h == 400, "{w}x{h}");
        let c = largest_crop(5.0, None, (600, 400));
        assert!(crop_fits(&c, (600, 400)));
        let (w, h) = crop_output_size(&c, (600, 400));
        assert!((w as f32 / h as f32 - 1.5).abs() < 0.02, "{w}x{h}");
    }

    #[test]
    fn footprint_counts_photo_pixels_per_output_pixel() {
        assert_eq!(pixel_footprint(&IDENTITY, (1000, 500), (250, 125)), 4.0);
        let half = window([0.0, 0.0, 0.5, 0.5]);
        assert_eq!(pixel_footprint(&half, (1000, 500), (500, 250)), 1.0);
    }

    #[test]
    fn on_photo_has_a_little_slack_only() {
        assert!(on_photo([0.0, 1.0]));
        assert!(on_photo([-0.00005, 1.00005]));
        assert!(!on_photo([-0.01, 0.5]));
        assert!(!on_photo([0.5, 1.01]));
    }

    #[test]
    fn invert_undoes_a_crop() {
        let crop = Crop {
            left: 0.1,
            top: 0.2,
            right: 0.7,
            bottom: 0.9,
            angle: 7.0,
        };
        let a = crop_to_display(&crop, (60, 40));
        let inv = invert(&a).unwrap();
        for (u, v) in [(0.0, 0.0), (0.3, 0.8), (1.0, 0.5)] {
            let d = apply(&a, u, v);
            let back = apply(&inv, d[0], d[1]);
            assert!((back[0] - u).abs() < 1e-5 && (back[1] - v).abs() < 1e-5);
        }
        assert_eq!(invert(&[[0.0; 3]; 2]), None);
    }
}
