//! GPU tests of the camera profile stage against the CPU reference.

use std::sync::Arc;

use rawlab_core::develop::{ProfileTable, demosaic, develop_pixel, hsv_to_rgb};
use rawlab_core::synthetic::pattern_frame;
use rawlab_core::{DevelopParams, EditRecipe, Profile, color};

use super::*;

/// A frame sweeping every hue left to right and saturation top to bottom, at two
/// brightnesses (top and bottom halves), so a table's hue, saturation and value axes all show.
fn hue_wheel() -> RawFrame {
    pattern_frame(48, 32, |x, y| {
        let s = 0.1 + 0.85 * (y % 16) as f32 / 15.0;
        let v = if y < 16 { 0.25 } else { 0.7 };
        hsv_to_rgb([x as f32 / 48.0 * 6.0, s, v])
    })
}

/// A table that moves every axis: hue shifts both ways (so hues wrap at red), saturation
/// scales, and value scales that differ across three value planes.
fn busy_table() -> ProfileTable {
    let (hd, sd, vd) = (12u32, 4u32, 3u32);
    let mut entries = Vec::new();
    for vi in 0..vd {
        for hi in 0..hd {
            for si in 0..sd {
                let shift = if hi % 2 == 0 { 25.0 } else { -30.0 };
                entries.push([shift, 0.8 + 0.15 * si as f32, 0.9 + 0.1 * vi as f32]);
            }
        }
    }
    ProfileTable {
        hue_divs: hd,
        sat_divs: sd,
        val_divs: vd,
        srgb_values: false,
        entries,
    }
}

/// The CPU reference for `params` on `frame` (no crop, lens or rotation: one output pixel per
/// sensor pixel), as RGBA8.
fn cpu_rgba(frame: &RawFrame, params: &DevelopParams) -> Vec<u8> {
    let cam = demosaic(frame, Demosaic::for_process(params.process));
    cam.iter()
        .flat_map(|&px| {
            let out = develop_pixel(px, params);
            let enc = |c: f32| (color::srgb_encode(c) * 255.0 + 0.5) as u8;
            [enc(out[0]), enc(out[1]), enc(out[2]), 255]
        })
        .collect()
}

fn assert_close(gpu: &[u8], cpu: &[u8], what: &str) {
    let worst = gpu
        .iter()
        .zip(cpu)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(worst <= 2, "{what}: GPU differs from CPU by {worst}/255");
}

#[test]
fn profiles_match_cpu_in_export_and_preview() {
    let Some(g) = gpu() else { return };
    let frame = hue_wheel();
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let standard = DevelopParams::resolve(&frame, &EditRecipe::default());
    let matrix = DevelopParams::resolve(
        &frame,
        &EditRecipe {
            profile: Profile::CameraMatrix,
            ..Default::default()
        },
    );
    let mut busy = standard.clone();
    busy.profile.table = Some(Arc::new(busy_table()));
    // A DCP-like profile: the busy table, plus a look table indexed by sRGB value after
    // exposure, with its rows after the lookup table's in the buffer.
    let mut look = busy.clone();
    look.profile.look = Some(Arc::new(ProfileTable {
        srgb_values: true,
        entries: busy_table()
            .entries
            .iter()
            .map(|e| [-e[0], 2.0 - e[1], e[2]])
            .collect(),
        ..busy_table()
    }));
    for (what, params) in [
        ("standard", &standard),
        ("camera matrix", &matrix),
        ("busy table", &busy),
        ("look table", &look),
    ] {
        let cpu = cpu_rgba(&frame, params);
        let (_, _, export) =
            g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, params)
                .unwrap();
        assert_close(&export, &cpu, what);
        let target = create_output_texture(&g.h.device, frame.width, frame.height);
        g.p.render(&g.h.device, &g.h.queue, &img, params, &target);
        assert_close(&read_texture(&g, &target), &cpu, what);
    }
    // The profiles really differ, so the comparison above means something.
    assert_ne!(cpu_rgba(&frame, &standard), cpu_rgba(&frame, &matrix));
    assert_ne!(cpu_rgba(&frame, &standard), cpu_rgba(&frame, &busy));
    assert_ne!(cpu_rgba(&frame, &busy), cpu_rgba(&frame, &look));
}
