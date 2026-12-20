//! GPU tests. They compare GPU output with the CPU reference pipeline on synthetic frames.
//! Skipped (with a note) when no GPU adapter exists. Safe to run in parallel: the device is
//! shared read-only by the tests running at once (see [`gpu`]), and every test creates its own
//! textures.

use std::sync::{Arc, Mutex, OnceLock, Weak};

use rawlab_core::synthetic::{flat_frame, gradient_frame, pattern_frame};
use rawlab_core::{
    DevelopParams, EditRecipe, LensCorrection, LensProfile, Orientation, RawFrame, WhiteBalance, render_cpu,
};

use super::*;
use rawlab_core::develop::Demosaic;

mod detail;
mod effects;
mod grading;
mod local_tone;
mod masks;
mod output;
mod profile;
mod sample;
mod spots;
mod view;
use crate::device::Headless;
use crate::pipelines::{MAX_PREVIEWS_IN_FLIGHT, Pipelines, create_output_texture};
use crate::readback::{EXPORT_ATTEMPTS, band_rows, readback_is_complete, retry_incomplete};

struct Gpu {
    h: Headless,
    p: Pipelines,
}

/// The device for a test, shared with the tests running at the same time and dropped when
/// the last of them ends.
///
/// Not a static that lives until exit: a software driver (Mesa lavapipe in Linux CI) compiles
/// shaders on threads of its own, and a process that exits with the device still alive can
/// tear down LLVM under a compile still running, which crashed test processes after their test
/// had passed (about 1 run in 100 under load). Dropping the device waits for those threads.
fn gpu() -> Option<Arc<Gpu>> {
    static SHARED: Mutex<Weak<Gpu>> = Mutex::new(Weak::new());
    static NO_GPU: OnceLock<()> = OnceLock::new();
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(g) = shared.upgrade() {
        return Some(g);
    }
    if NO_GPU.get().is_some() {
        return None;
    }
    match Headless::new() {
        Ok(h) => {
            let p = Pipelines::new(&h.device);
            let g = Arc::new(Gpu { h, p });
            *shared = Arc::downgrade(&g);
            Some(g)
        }
        Err(e) => {
            eprintln!("skipping GPU tests: {e}");
            let _ = NO_GPU.set(());
            None
        }
    }
}

/// The demosaic new recipes (`EditRecipe::default()`) render with.
fn current_demosaic() -> Demosaic {
    Demosaic::for_process(rawlab_core::recipe::ProcessVersion::CURRENT)
}

fn render_gpu(g: &Gpu, frame: &RawFrame, recipe: &EditRecipe) -> (u32, u32, Vec<u8>) {
    let demosaic = Demosaic::for_process(recipe.process());
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, frame, demosaic).unwrap();
    let params = DevelopParams::resolve(frame, recipe);
    g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
        .unwrap()
}

/// Largest per-channel difference between GPU RGBA and CPU RGB output.
fn max_diff(gpu: &[u8], cpu: &[u8]) -> u8 {
    gpu.as_chunks::<4>()
        .0
        .iter()
        .zip(cpu.as_chunks::<3>().0)
        .flat_map(|(g, c)| (0..3).map(move |i| g[i].abs_diff(c[i])))
        .max()
        .unwrap_or(0)
}

/// Where and how GPU RGBA differs from CPU RGB, for failure messages of flaky tests.
fn describe_mismatch(gpu: &[u8], cpu: &[u8], width: usize) -> String {
    let px: Vec<_> = gpu
        .as_chunks::<4>()
        .0
        .iter()
        .zip(cpu.as_chunks::<3>().0)
        .collect();
    let bad: Vec<usize> = (0..px.len())
        .filter(|&i| (0..3).any(|c| px[i].0[c].abs_diff(px[i].1[c]) > 2))
        .collect();
    let zero = gpu.iter().all(|&b| b == 0);
    let (first, last) = (
        bad.first().copied().unwrap_or(0),
        bad.last().copied().unwrap_or(0),
    );
    format!(
        "{} of {} pixels differ (rows {}..={}); first at ({}, {}): gpu {:?} cpu {:?}; all zero: {zero}",
        bad.len(),
        px.len(),
        first / width,
        last / width,
        first % width,
        first / width,
        px.get(first).map(|p| *p.0),
        px.get(first).map(|p| *p.1),
    )
}

fn assert_matches_cpu(frame: &RawFrame, recipe: &EditRecipe) {
    let Some(g) = gpu() else { return };
    let (w, h, gpu_px) = render_gpu(&g, frame, recipe);
    let cpu = render_cpu(frame, recipe);
    assert_eq!((w, h), (cpu.width, cpu.height));
    let d = max_diff(&gpu_px, &cpu.pixels);
    assert!(d <= 2, "GPU differs from CPU reference by {d}/255 for {recipe:?}");
}

fn mean_rgb(px: &[u8]) -> [f32; 3] {
    let n = (px.len() / 4) as f32;
    let mut s = [0f32; 3];
    for p in px.as_chunks::<4>().0 {
        for i in 0..3 {
            s[i] += p[i] as f32;
        }
    }
    s.map(|v| v / n)
}

#[test]
fn default_render_matches_cpu() {
    assert_matches_cpu(&gradient_frame(64, 48), &EditRecipe::default());
}

#[test]
fn exposure_matches_cpu() {
    assert_matches_cpu(
        &gradient_frame(64, 48),
        &EditRecipe {
            exposure: 1.3,
            ..Default::default()
        },
    );
    assert_matches_cpu(
        &gradient_frame(64, 48),
        &EditRecipe {
            exposure: -2.0,
            ..Default::default()
        },
    );
}

#[test]
fn contrast_matches_cpu() {
    assert_matches_cpu(
        &gradient_frame(64, 48),
        &EditRecipe {
            contrast: 70.0,
            ..Default::default()
        },
    );
    assert_matches_cpu(
        &gradient_frame(64, 48),
        &EditRecipe {
            contrast: -70.0,
            ..Default::default()
        },
    );
}

#[test]
fn highlights_and_shadows_match_cpu() {
    let r = EditRecipe {
        highlights: -80.0,
        shadows: 60.0,
        ..Default::default()
    };
    assert_matches_cpu(&gradient_frame(64, 48), &r);
}

#[test]
fn whites_and_blacks_match_cpu() {
    let r = EditRecipe {
        whites: 50.0,
        blacks: -50.0,
        ..Default::default()
    };
    assert_matches_cpu(&gradient_frame(64, 48), &r);
}

#[test]
fn every_process_version_matches_cpu() {
    // Full-strength Whites and Blacks, and enough exposure to reach the shoulder, in every
    // version (old recipes must keep rendering with their own math). Pulling Exposure down
    // shows the highlight data version 3 keeps and earlier versions clip.
    for (process_version, exposure, whites, blacks) in [
        (1, 0.7, 100.0, -100.0),
        (1, 0.7, -100.0, 100.0),
        (2, 0.7, 100.0, -100.0),
        (2, 0.7, -100.0, 100.0),
        (3, 0.7, 100.0, -100.0),
        (2, -1.5, 0.0, 0.0),
        (3, -1.5, 0.0, 0.0),
        (4, 0.7, 100.0, -100.0),
        (4, -1.5, 0.0, 0.0),
    ] {
        let r = EditRecipe {
            process_version,
            exposure,
            whites,
            blacks,
            ..Default::default()
        };
        assert_matches_cpu(&gradient_frame(64, 48), &r);
    }
}

#[test]
fn both_demosaics_match_cpu_on_fine_detail_and_borders() {
    // Fine colored stripes reach the gradient corrections; an odd size and a white balanced
    // mosaic check the parity-keeping border reflection and the balancing gains.
    let mut frame = pattern_frame(37, 29, |x, y| {
        let t = (x as f32 + 0.5 * y as f32) * std::f32::consts::TAU / 5.0;
        let s = 0.45 + 0.3 * t.sin();
        [s * 0.7, s, s * 0.5]
    });
    frame.as_shot_wb = [2.1, 1.0, 1.6];
    for process_version in [3, 4] {
        let r = EditRecipe {
            process_version,
            ..Default::default()
        };
        assert_matches_cpu(&frame, &r);
    }
}

#[test]
fn a_linear_dng_matches_cpu_in_old_and_new_process_versions() {
    // Per-channel black levels and colors up to the clip, through the whole pipeline.
    let frame = rawlab_core::synthetic::rgb_frame(33, 21, |x, y| {
        [
            x as f32 / 32.0,
            0.4 + 0.02 * (y % 7) as f32,
            1.0 - y as f32 / 20.0,
        ]
    });
    for process_version in [1, 3, 4, 6] {
        let r = EditRecipe {
            process_version,
            exposure: 0.3,
            ..Default::default()
        };
        assert_matches_cpu(&frame, &r);
    }
}

#[test]
fn highlight_reconstruction_matches_cpu_near_the_clip() {
    // Bright flat patches: below the blend, inside it, and with a channel clipped.
    for cam in [
        [0.8, 0.7, 0.75],
        [0.95, 0.9, 0.92],
        [1.0, 1.0, 0.9],
        [1.0, 1.0, 1.0],
    ] {
        for process_version in [2, 3] {
            let r = EditRecipe {
                process_version,
                exposure: -1.0,
                ..Default::default()
            };
            assert_matches_cpu(&flat_frame(16, 12, cam), &r);
        }
    }
}

#[test]
fn white_balance_matches_cpu() {
    let r = EditRecipe {
        white_balance: WhiteBalance::Custom {
            temperature: 3200.0,
            tint: 20.0,
        },
        ..Default::default()
    };
    assert_matches_cpu(&gradient_frame(64, 48), &r);
}

#[test]
fn every_orientation_matches_cpu() {
    for o in [
        Orientation::Normal,
        Orientation::FlipHorizontal,
        Orientation::Rotate180,
        Orientation::FlipVertical,
        Orientation::Transpose,
        Orientation::Rotate90,
        Orientation::Transverse,
        Orientation::Rotate270,
    ] {
        let mut f = gradient_frame(40, 24);
        f.orientation = o;
        assert_matches_cpu(&f, &EditRecipe::default());
    }
}

#[test]
fn small_preview_uses_mips_and_keeps_color() {
    let Some(g) = gpu() else { return };
    let frame = flat_frame(512, 256, [0.3, 0.4, 0.5]);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let (_, _, full) =
        g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
            .unwrap();

    // Render a 64x32 preview into its own texture and read it back.
    let target = create_output_texture(&g.h.device, 64, 32);
    g.p.render(&g.h.device, &g.h.queue, &img, &params, &target);
    let small = read_texture(&g, &target);
    let (a, b) = (mean_rgb(&full), mean_rgb(&small));
    for i in 0..3 {
        assert!((a[i] - b[i]).abs() <= 1.0, "{a:?} vs {b:?}");
    }
}

#[test]
fn rejects_images_larger_than_the_gpu_allows() {
    let Some(g) = gpu() else { return };
    let max = g.h.device.limits().max_texture_dimension_2d;
    let mut f = flat_frame(2, 2, [0.1; 3]);
    f.width = max + 2; // metadata only; upload must refuse before touching the data
    match GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &f, current_demosaic()) {
        Err(GpuError::TooLarge(..)) => {}
        Err(e) => panic!("wrong error: {e}"),
        Ok(_) => panic!("should refuse"),
    }
}

#[test]
fn display_size_follows_orientation() {
    let Some(g) = gpu() else { return };
    let mut f = flat_frame(30, 20, [0.2; 3]);
    f.orientation = Orientation::Rotate270;
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &f, current_demosaic()).unwrap();
    assert_eq!(img.display_size(), (20, 30));
    assert!(img.gpu_bytes() > 30 * 20 * 8);
}

fn read_texture(g: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let padded = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = g.h.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (padded * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = g.h.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    g.h.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    g.h.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap();
    data.chunks_exact(padded as usize)
        .flat_map(|r| r[..(w * 4) as usize].to_vec())
        .collect()
}

/// An engine of the test's own, dropped when the test ends (see [`gpu`] for why it is not a
/// static).
fn engine() -> Option<Engine> {
    Engine::headless().ok()
}

#[test]
fn gpu_memory_is_given_back_when_a_photo_goes() {
    let Some(e) = engine() else { return };
    e.wait_idle();
    let Some(before) = e.gpu_memory_bytes() else {
        return;
    };
    let frame = gradient_frame(512, 384);
    let img = e.load(&frame, current_demosaic()).unwrap();
    e.wait_idle();
    let loaded = e.gpu_memory_bytes().unwrap();
    // The half-float base image alone is 512 * 384 * 8 bytes.
    assert!(loaded >= before + 512 * 384 * 8, "{before} -> {loaded}");
    drop(img);
    e.wait_idle();
    let after = e.gpu_memory_bytes().unwrap();
    assert!(
        after <= before,
        "a dropped photo keeps its memory: {before} -> {after}"
    );
}

#[test]
fn engine_preview_recreates_only_on_resize() {
    let Some(e) = engine() else { return };
    let frame = gradient_frame(128, 96);
    let img = e.load(&frame, current_demosaic()).unwrap();
    let p = DevelopParams::resolve(&frame, &EditRecipe::default());
    let mut target = None;
    assert!(e.render_preview(&img, &p, &mut target, (64, 48)));
    assert!(!e.render_preview(&img, &p, &mut target, (64, 48)));
    assert!(e.render_preview(&img, &p, &mut target, (32, 24)));
    assert_eq!(target.as_ref().map(|t| (t.width(), t.height())), Some((32, 24)));
    e.wait_idle();
}

/// Width and height from a JPEG's start-of-frame marker.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            return None;
        }
        let marker = bytes[i + 1];
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        if (0xC0..=0xC2).contains(&marker) {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

#[test]
fn export_writes_full_size_jpeg_in_display_orientation() {
    let Some(e) = engine() else { return };
    let mut frame = gradient_frame(120, 80);
    frame.orientation = Orientation::Rotate90;
    let img = e.load(&frame, current_demosaic()).unwrap();
    let p = DevelopParams::resolve(
        &frame,
        &EditRecipe {
            exposure: 0.5,
            ..Default::default()
        },
    );
    let (w, h, px) = e.render_full_rgba(&img, &p).unwrap();
    let path = std::env::temp_dir().join(format!("rawlab-gpu-export-{}.jpg", std::process::id()));
    rawlab_core::export::write_jpeg(&path, w, h, &px, rawlab_core::export::PixelLayout::Rgba8, 92).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(jpeg_size(&bytes), Some((80, 120)));
}

#[test]
fn reused_uniform_buffer_tracks_each_render() {
    // The develop parameters live in one buffer per image; consecutive renders with different
    // recipes must each use their own values.
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(48, 32);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    for recipe in [
        EditRecipe {
            exposure: 1.0,
            ..Default::default()
        },
        EditRecipe {
            exposure: -1.0,
            contrast: 50.0,
            ..Default::default()
        },
        EditRecipe::default(),
    ] {
        let params = DevelopParams::resolve(&frame, &recipe);
        let (_, _, px) =
            g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
                .unwrap();
        let d = max_diff(&px, &render_cpu(&frame, &recipe).pixels);
        assert!(d <= 2, "render with {recipe:?} differs by {d}/255");
    }
}

#[test]
fn engine_and_image_can_move_to_a_worker_thread() {
    // The app exports on a worker thread with a cloned Engine and a shared GpuImage.
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Engine>();
    assert_send_sync::<GpuImage>();
}

#[test]
fn export_ignores_previews_rendered_at_the_same_time() {
    // The app exports on a worker thread while the UI keeps rendering previews of the same
    // image with whatever the sliders say now. The export must use its own recipe only.
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 40);
    let img = std::sync::Arc::new(
        GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap(),
    );
    let export_recipe = EditRecipe {
        exposure: 1.0,
        ..Default::default()
    };
    let preview_recipe = EditRecipe {
        exposure: -2.0,
        contrast: 60.0,
        ..Default::default()
    };
    let export_params = DevelopParams::resolve(&frame, &export_recipe);
    let preview_params = DevelopParams::resolve(&frame, &preview_recipe);
    let expected = render_cpu(&frame, &export_recipe).pixels;
    let preview = create_output_texture(&g.h.device, 32, 20);

    std::thread::scope(|s| {
        let exporter = s.spawn(|| {
            (0..20)
                .map(|_| {
                    g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &export_params)
                        .unwrap()
                        .2
                })
                .collect::<Vec<_>>()
        });
        // Previews in a tight loop with no waiting: the engine itself must keep the GPU queue
        // short (MAX_PREVIEWS_IN_FLIGHT), or the export reads back zeros (issue 8).
        while !exporter.is_finished() {
            g.p.render(&g.h.device, &g.h.queue, &img, &preview_params, &preview);
            assert!(g.p.previews_in_flight() <= MAX_PREVIEWS_IN_FLIGHT);
        }
        for (n, px) in exporter.join().unwrap().iter().enumerate() {
            let d = max_diff(px, &expected);
            assert!(
                d <= 2,
                "export {n} picked up preview settings: differs by {d}/255. {}",
                describe_mismatch(px, &expected, 64)
            );
        }
    });
}

#[test]
fn resized_export_has_the_requested_size_and_same_look() {
    use rawlab_core::export::{Resize, output_size};
    let Some(e) = engine() else { return };
    let frame = gradient_frame(240, 160);
    let img = e.load(&frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let size = output_size(img.display_size(), Resize::LongEdge(60), true);
    let (w, h, small) = e.render_rgba(&img, &params, size).unwrap();
    assert_eq!((w, h), (60, 40));
    assert_eq!(small.len(), 60 * 40 * 4);
    let (_, _, full) = e.render_full_rgba(&img, &params).unwrap();
    let (a, b) = (mean_rgb(&small), mean_rgb(&full));
    for c in 0..3 {
        assert!((a[c] - b[c]).abs() < 2.0, "{a:?} vs {b:?}");
    }
}

#[test]
fn vibrance_and_saturation_match_cpu() {
    let frame = gradient_frame(64, 48);
    for (vibrance, saturation) in [
        (60.0, 0.0),
        (-80.0, 0.0),
        (0.0, 45.0),
        (0.0, -100.0),
        (40.0, -30.0),
    ] {
        assert_matches_cpu(
            &frame,
            &EditRecipe {
                vibrance,
                saturation,
                ..Default::default()
            },
        );
    }
}

#[test]
fn oversized_export_is_an_error() {
    let Some(e) = engine() else { return };
    let frame = gradient_frame(16, 16);
    let img = e.load(&frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let too_big = e.device.limits().max_texture_dimension_2d + 1;
    assert!(matches!(
        e.render_rgba(&img, &params, (too_big, 10)),
        Err(GpuError::TooLarge(..))
    ));
}

#[test]
fn color_mixer_matches_cpu() {
    let frame = gradient_frame(64, 48);
    // Every range at once, with hue, saturation and luminance pulling different ways.
    let mut r = EditRecipe::default();
    for (i, b) in r.hsl.iter_mut().enumerate() {
        let s = if i % 2 == 0 { 1.0 } else { -1.0 };
        *b = rawlab_core::HslBand {
            hue: 70.0 * s,
            saturation: -50.0 * s,
            luminance: 40.0 * s,
        };
    }
    assert_matches_cpu(&frame, &r);
    // A single range at full strength.
    let mut r = EditRecipe::default();
    r.hsl[5] = rawlab_core::HslBand {
        hue: -100.0,
        saturation: 100.0,
        luminance: -100.0,
    };
    assert_matches_cpu(&frame, &r);
}

#[test]
fn tone_curve_matches_cpu() {
    use rawlab_core::CurvePoint as P;
    let frame = gradient_frame(64, 48);
    let mut r = EditRecipe::default();
    r.tone_curve.point = vec![
        P { x: 0.0, y: 12.0 },
        P { x: 70.0, y: 50.0 },
        P { x: 190.0, y: 215.0 },
        P { x: 255.0, y: 245.0 },
    ];
    r.tone_curve.red = vec![
        P { x: 0.0, y: 0.0 },
        P { x: 128.0, y: 140.0 },
        P { x: 255.0, y: 255.0 },
    ];
    r.tone_curve.blue = vec![
        P { x: 0.0, y: 0.0 },
        P { x: 128.0, y: 112.0 },
        P { x: 255.0, y: 255.0 },
    ];
    assert_matches_cpu(&frame, &r);
    let mut r = EditRecipe::default();
    r.tone_curve.shadows = 60.0;
    r.tone_curve.darks = -30.0;
    r.tone_curve.lights = 40.0;
    r.tone_curve.highlights = -70.0;
    r.tone_curve.split_midtones = 40.0;
    assert_matches_cpu(&frame, &r);
}

#[test]
fn all_new_controls_together_match_cpu() {
    let frame = gradient_frame(80, 52);
    let mut r = EditRecipe {
        exposure: 0.4,
        contrast: 25.0,
        shadows: 30.0,
        vibrance: 35.0,
        saturation: 10.0,
        ..Default::default()
    };
    r.hsl[2].hue = -40.0;
    r.hsl[4].saturation = 60.0;
    r.tone_curve.lights = 30.0;
    assert_matches_cpu(&frame, &r);
}

#[test]
fn clarity_texture_and_dehaze_match_cpu() {
    let frame = gradient_frame(96, 64);
    for (texture, clarity, dehaze) in [
        (0.0, 100.0, 0.0),
        (0.0, -100.0, 0.0),
        (100.0, 0.0, 0.0),
        (-60.0, 0.0, 0.0),
        (0.0, 0.0, 80.0),
        (0.0, 0.0, -70.0),
        (40.0, 55.0, 30.0),
    ] {
        assert_matches_cpu(
            &frame,
            &EditRecipe {
                texture,
                clarity,
                dehaze,
                ..Default::default()
            },
        );
    }
}

#[test]
fn local_controls_follow_orientation() {
    // The guides stay in sensor orientation; the develop pass must sample them with the same
    // source coordinates as the base image.
    let mut frame = gradient_frame(72, 40);
    for o in [
        Orientation::Rotate90,
        Orientation::Rotate180,
        Orientation::Rotate270,
    ] {
        frame.orientation = o;
        assert_matches_cpu(
            &frame,
            &EditRecipe {
                clarity: 80.0,
                dehaze: 40.0,
                ..Default::default()
            },
        );
    }
}

/// A smooth but detailed frame with Sony-style lens data: barrel distortion, red and blue CA
/// and a stop of vignetting toward the corners.
fn lens_frame(w: u32, h: u32) -> RawFrame {
    let mut f = pattern_frame(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        // Fine enough that a pixel of misplaced red or blue shows clearly.
        let wave = 0.5 + 0.3 * (u * w as f32 / 5.0).sin() * (v * h as f32 / 7.0).cos();
        [0.2 + 0.5 * u * wave, 0.15 + 0.6 * wave, 0.1 + 0.5 * v * wave]
    });
    f.lens.embedded = LensProfile::from_sony(
        &[5, 0, -150, -400, -700, -900],
        Some(&[10, 0, 8000, 16000, 24000, 30000, 0, -8000, -16000, -24000, -30000]),
        Some(&[5, 0, 3000, 6000, 8192, 9500]),
    );
    f.lens.auto_ca = Some([1.012, 0.990]);
    f
}

#[test]
fn lens_corrections_match_cpu() {
    let frame = lens_frame(160, 112);
    let lens = |l: LensCorrection| EditRecipe {
        lens: l,
        ..Default::default()
    };
    for l in [
        LensCorrection {
            profile: true,
            ..Default::default()
        },
        LensCorrection {
            remove_ca: true,
            ..Default::default()
        },
        LensCorrection {
            profile: true,
            remove_ca: true,
            profile_distortion: 200.0,
            profile_vignetting: 50.0,
            ..Default::default()
        },
        LensCorrection {
            distortion: 80.0,
            ..Default::default()
        },
        LensCorrection {
            distortion: -100.0,
            vignetting: 60.0,
            vignette_midpoint: 20.0,
            ..Default::default()
        },
        LensCorrection {
            vignetting: -100.0,
            ..Default::default()
        },
    ] {
        assert_matches_cpu(&frame, &lens(l));
    }
}

#[test]
fn measured_ca_correction_matches_cpu_without_a_profile() {
    let mut frame = lens_frame(80, 60);
    frame.lens.embedded = None;
    let r = EditRecipe {
        lens: LensCorrection {
            remove_ca: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_matches_cpu(&frame, &r);
}

#[test]
fn lens_corrections_follow_orientation_and_mix_with_local_controls() {
    let mut frame = lens_frame(72, 48);
    for o in [
        Orientation::Rotate90,
        Orientation::Rotate180,
        Orientation::Transverse,
    ] {
        frame.orientation = o;
        let r = EditRecipe {
            exposure: 0.3,
            clarity: 60.0,
            dehaze: 30.0,
            lens: LensCorrection {
                profile: true,
                remove_ca: true,
                vignetting: 30.0,
                ..Default::default()
            },
            ..Default::default()
        };
        assert_matches_cpu(&frame, &r);
    }
}

#[test]
fn lens_corrections_change_the_picture() {
    let Some(g) = gpu() else { return };
    let frame = lens_frame(96, 64);
    let base = render_gpu(&g, &frame, &EditRecipe::default()).2;
    let r = EditRecipe {
        lens: LensCorrection {
            profile: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let px = render_gpu(&g, &frame, &r).2;
    let changed = px.iter().zip(&base).filter(|(a, b)| a.abs_diff(**b) > 3).count();
    assert!(changed > px.len() / 10, "only {changed} values changed");
    // Vignetting correction brightens the corners more than the centre.
    let at = |px: &[u8], x: usize, y: usize| px[(y * 96 + x) * 4 + 1] as i32;
    assert!(at(&px, 1, 1) - at(&base, 1, 1) > at(&px, 48, 32) - at(&base, 48, 32));
}

#[test]
fn guides_are_built_at_the_planned_size() {
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(2100, 30);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let (cb, tb) = rawlab_core::local::guide_blocks(2100, 30);
    assert_eq!((cb, tb), (4, 1));
    let t = &img.local_textures(&g.h.device, &g.h.queue, &g.p).guides;
    assert_eq!((t.clarity.width(), t.clarity.height()), (525, 8));
    assert_eq!((t.texture.width(), t.texture.height()), (2100, 30));
    assert!(img.gpu_bytes() > 2100 * 30 * 8 * 4 / 3 + 525 * 8 * 8);
}

#[test]
fn guides_are_built_only_when_a_recipe_needs_them() {
    // Opening a photo must not pay for Texture, Clarity and Dehaze until one is used.
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 40);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let base_only = img.gpu_bytes();
    let target = create_output_texture(&g.h.device, 64, 40);

    let plain = EditRecipe {
        exposure: 0.5,
        contrast: 30.0,
        ..Default::default()
    };
    g.p.render(
        &g.h.device,
        &g.h.queue,
        &img,
        &DevelopParams::resolve(&frame, &plain),
        &target,
    );
    let (_, _, px) =
        g.p.render_full_rgba(
            &g.h.device,
            &g.h.queue,
            &img,
            &DevelopParams::resolve(&frame, &plain),
        )
        .unwrap();
    assert!(!img.has_guides(), "no guides for a recipe without local controls");
    assert_eq!(img.gpu_bytes(), base_only);
    assert!(max_diff(&px, &render_cpu(&frame, &plain).pixels) <= 2);

    let local = EditRecipe {
        clarity: 50.0,
        ..plain.clone()
    };
    g.p.render(
        &g.h.device,
        &g.h.queue,
        &img,
        &DevelopParams::resolve(&frame, &local),
        &target,
    );
    assert!(img.has_guides(), "first use builds the guides");
    assert!(img.gpu_bytes() > base_only);
    let (_, _, px) =
        g.p.render_full_rgba(
            &g.h.device,
            &g.h.queue,
            &img,
            &DevelopParams::resolve(&frame, &local),
        )
        .unwrap();
    assert!(max_diff(&px, &render_cpu(&frame, &local).pixels) <= 2);

    // Back to a plain recipe: still matches, now with the real guides sitting unused.
    let (_, _, px) =
        g.p.render_full_rgba(
            &g.h.device,
            &g.h.queue,
            &img,
            &DevelopParams::resolve(&frame, &plain),
        )
        .unwrap();
    assert!(max_diff(&px, &render_cpu(&frame, &plain).pixels) <= 2);
}

#[test]
fn export_builds_guides_while_previews_render() {
    // The first export with Clarity can be the one that builds the guides, on a worker thread,
    // while the UI thread keeps rendering plain previews of the same image.
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 40);
    let img = std::sync::Arc::new(
        GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap(),
    );
    let export_recipe = EditRecipe {
        clarity: 60.0,
        dehaze: 30.0,
        ..Default::default()
    };
    let export_params = DevelopParams::resolve(&frame, &export_recipe);
    let preview_params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let expected = render_cpu(&frame, &export_recipe).pixels;
    let preview = create_output_texture(&g.h.device, 32, 20);
    std::thread::scope(|s| {
        let exporter = s.spawn(|| {
            g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &export_params)
                .unwrap()
                .2
        });
        // Unpaced on purpose: the engine keeps the GPU queue short (issue 8).
        while !exporter.is_finished() {
            g.p.render(&g.h.device, &g.h.queue, &img, &preview_params, &preview);
        }
        let d = max_diff(&exporter.join().unwrap(), &expected);
        assert!(d <= 2, "export with freshly built guides differs by {d}/255");
    });
}

/// Mean absolute difference (0..255 units, first channel) between a preview rendered at 1/4
/// size and the full-size export box-downscaled to the same size in linear light.
fn preview_vs_downscaled_export(g: &Gpu, frame: &RawFrame, recipe: &EditRecipe) -> f32 {
    const K: u32 = 4;
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(frame, recipe);
    let (w, h, full) =
        g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
            .unwrap();
    let (pw, ph) = (w / K, h / K);
    let tex = create_output_texture(&g.h.device, pw, ph);
    g.p.render(&g.h.device, &g.h.queue, &img, &params, &tex);
    let preview = read_texture(g, &tex);
    let linear = |v: u8| {
        let c = v as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut total = 0.0;
    for y in 0..ph {
        for x in 0..pw {
            let mut acc = 0.0;
            for dy in 0..K {
                for dx in 0..K {
                    acc += linear(full[(((y * K + dy) * w + x * K + dx) * 4) as usize]);
                }
            }
            let down = rawlab_core::color::srgb_encode(acc / (K * K) as f32) * 255.0;
            total += (down - preview[((y * pw + x) * 4) as usize] as f32).abs();
        }
    }
    total / (pw * ph) as f32
}

#[test]
fn preview_of_local_controls_matches_downscaled_export() {
    // The preview reads the pixel from a mip level while the guides come from full resolution,
    // so detail finer than a preview pixel drops out of the preview. It drops out of a
    // downscaled export too: the preview must look like the export viewed at the same size.
    let Some(g) = gpu() else { return };
    for period in [8, 32] {
        let frame = rawlab_core::synthetic::pattern_frame(512, 512, |x, y| {
            let s = if (x / (period / 2)) % 2 == 0 { 0.06 } else { -0.06 };
            let v = 0.2 + 0.2 * (y as f32 / 512.0) + s;
            [v, v * 0.9, v * 1.1]
        });
        for (texture, clarity) in [
            (0.0, 0.0),
            (100.0, 0.0),
            (0.0, 100.0),
            (-100.0, -100.0),
            (100.0, 100.0),
        ] {
            let r = EditRecipe {
                texture,
                clarity,
                ..Default::default()
            };
            let d = preview_vs_downscaled_export(&g, &frame, &r);
            assert!(
                d < 1.5,
                "period {period}, texture {texture}, clarity {clarity}: differs by {d:.2}/255"
            );
        }
    }
}

#[test]
fn local_controls_match_cpu_on_detailed_image_with_large_guide_blocks() {
    // Wide enough that both guides average blocks (clarity 8 px, texture 2 px), with edges
    // and fine stripes so there is real local detail for Clarity and Texture to act on.
    let Some(g) = gpu() else { return };
    let (w, h) = (4200, 96);
    assert_eq!(rawlab_core::local::guide_blocks(w, h), (8, 2));
    let frame = pattern_frame(w, h, |x, y| {
        let step = if (x / 300) % 2 == 0 { 0.15 } else { 0.35 };
        let stripe = if (x / 3) % 2 == 0 { 0.04 } else { -0.04 };
        let v = step + stripe + 0.1 * (y as f32 / h as f32);
        [v * 1.1, v, v * 0.8]
    });
    let base = render_gpu(&g, &frame, &EditRecipe::default()).2;
    for (texture, clarity, dehaze) in [
        (100.0, 0.0, 0.0),
        (0.0, 100.0, 0.0),
        (-100.0, -100.0, 0.0),
        (50.0, 60.0, 40.0),
    ] {
        let r = EditRecipe {
            texture,
            clarity,
            dehaze,
            ..Default::default()
        };
        assert_matches_cpu(&frame, &r);
        // And the controls really changed the picture, so the match is not trivial.
        let px = render_gpu(&g, &frame, &r).2;
        let changed = px.iter().zip(&base).filter(|(a, b)| a.abs_diff(**b) > 3).count();
        assert!(changed > px.len() / 20, "{r:?} changed only {changed} values");
    }
}

#[test]
fn unfinished_readback_is_retried_then_reported() {
    // Needs no GPU: the retry logic around the export readback.
    let good = vec![10, 20, 30, 255, 40, 50, 60, 255];
    let unfinished = vec![0u8; 8];
    assert!(readback_is_complete(&good));
    assert!(!readback_is_complete(&unfinished));
    assert!(!readback_is_complete(&[1u8, 2, 3, 255, 1, 2, 3, 254]));
    assert!(readback_is_complete(&[1u16, 2, 3, u16::MAX]));
    assert!(!readback_is_complete(&[1u16, 2, 3, 255]));

    let mut calls = 0;
    let r = retry_incomplete(|| {
        calls += 1;
        Ok((
            2,
            1,
            if calls < 3 {
                unfinished.clone()
            } else {
                good.clone()
            },
        ))
    });
    assert_eq!(r.unwrap().2, good, "a later complete attempt is used");
    assert_eq!(calls, 3);

    let mut calls = 0;
    let r = retry_incomplete(|| {
        calls += 1;
        Ok((2, 1, unfinished.clone()))
    });
    assert!(
        matches!(r, Err(GpuError::Readback(_))),
        "never writes an unfinished image"
    );
    assert_eq!(calls, EXPORT_ATTEMPTS);

    let mut calls = 0;
    let r = retry_incomplete::<u8>(|| {
        calls += 1;
        Err(GpuError::Readback("lost".into()))
    });
    assert!(r.is_err());
    assert_eq!(calls, 1, "real errors are not retried");
}

#[test]
fn develop_output_is_opaque() {
    // The export's unfinished-readback check relies on every rendered pixel having alpha 1.
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 40);
    let recipe = EditRecipe {
        exposure: 3.0,
        contrast: 100.0,
        shadows: -100.0,
        ..Default::default()
    };
    let (_, _, px) = render_gpu(&g, &frame, &recipe);
    assert!(px.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
}

#[test]
fn prepare_guides_builds_them_ahead_of_the_first_local_render() {
    let Some(e) = engine() else { return };
    let frame = gradient_frame(64, 40);
    let img = e.load(&frame, current_demosaic()).unwrap();
    assert!(!img.has_guides());
    e.prepare_guides(&img);
    assert!(img.has_guides());
    e.prepare_guides(&img); // a second call is free and changes nothing
    let r = EditRecipe {
        texture: 40.0,
        ..Default::default()
    };
    let (_, _, px) = e
        .render_full_rgba(&img, &DevelopParams::resolve(&frame, &r))
        .unwrap();
    assert!(max_diff(&px, &render_cpu(&frame, &r).pixels) <= 2);
}

#[test]
fn preview_renders_never_queue_more_than_the_limit() {
    let Some(g) = gpu() else { return };
    // A private pipeline set, so other tests' previews do not share the counter.
    let p = Pipelines::new(&g.h.device);
    let frame = gradient_frame(64, 40);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &p, &frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let target = create_output_texture(&g.h.device, 64, 40);
    for _ in 0..200 {
        p.render(&g.h.device, &g.h.queue, &img, &params, &target);
        assert!(p.previews_in_flight() <= MAX_PREVIEWS_IN_FLIGHT);
    }
    assert_eq!(p.previews_in_flight(), MAX_PREVIEWS_IN_FLIGHT);
}

#[test]
fn readback_bands_fit_the_buffer_limit() {
    // 61 MP at 16 bits: 9504 px rows of 76032 bytes; a 64 MB band holds 882 rows.
    let row = 9504 * 8;
    let rows = band_rows(row, 6336, 64 << 20).unwrap();
    assert_eq!(rows, 882);
    assert!(row * rows as u64 <= 64 << 20);
    assert_eq!(
        band_rows(1024, 10, 1 << 30),
        Some(10),
        "a small image is one band"
    );
    assert_eq!(band_rows(1 << 20, 10, 1000), None, "not even one row fits");
}
