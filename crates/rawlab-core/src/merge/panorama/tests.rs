//! Panorama tests on synthetic turned frames.

use super::blend::stitch_images;
use super::crop::fit_within;
use super::projection::Cylinder;
use super::stitch::pans_along_x;
use super::*;
use crate::decode::{Orientation, SensorLayout};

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
fn a_wide_result_is_scaled_to_fit_the_largest_image() {
    let img = Image {
        w: 400,
        h: 100,
        rgb: vec![[0.5, 0.25, 0.125]; 400 * 100],
    };
    let small = fit_within(img.clone(), 100);
    assert_eq!((small.w, small.h), (100, 25));
    assert!(small.rgb.iter().all(|p| (p[0] - 0.5).abs() < 1e-6));
    let same = fit_within(img, 400);
    assert_eq!((same.w, same.h), (400, 100));
}

#[test]
fn scaling_down_averages_each_block_and_reaches_the_last_column() {
    // A ramp: each output pixel is the mean of the 4 source columns it covers.
    let ramp = |w: usize| Image {
        w,
        h: 100,
        rgb: (0..w * 100).map(|i| [(i % w) as f32; 3]).collect(),
    };
    let small = fit_within(ramp(400), 100);
    for (x, px) in small.rgb.iter().take(small.w).enumerate() {
        let want = (4 * x) as f32 + 1.5;
        assert!((px[0] - want).abs() < 1e-3, "column {x}");
    }
    // An odd ratio still covers the source's last column.
    let odd = fit_within(ramp(401), 100);
    assert_eq!((odd.w, odd.h), (100, 24));
    assert!(odd.rgb[99][0] > 396.0);
}

#[test]
fn stitching_raw_frames_gives_a_linear_rgb_frame_within_the_limit() {
    // Two Bayer frames of the scene, turned 110 pixels apart.
    let frame = |pan: f32| {
        let s = shot(pan, 0.0, 1.0);
        crate::synthetic::pattern_frame(W as u32, H as u32, |x, y| s.rgb[y as usize * W + x as usize])
    };
    let pano = stitch(&[frame(0.0), frame(110.0)], Some(F), 200).unwrap();
    assert_eq!(pano.frame.layout, SensorLayout::Rgb);
    assert_eq!(pano.frame.width.max(pano.frame.height), 200);
    assert_eq!(
        pano.frame.data.len(),
        (pano.frame.width * pano.frame.height * 3) as usize
    );
    // Too small to search for overlap: refused, not a panic.
    let tiny = crate::synthetic::flat_frame(64, 48, [0.4; 3]);
    assert!(stitch(&[tiny.clone(), tiny], None, 1000).is_err());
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
