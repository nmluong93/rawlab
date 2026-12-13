//! GPU tests. They compare GPU output with the CPU reference pipeline on synthetic frames.
//! Skipped (with a note) when no GPU adapter exists. Safe to run in parallel: the device is
//! shared read-only through a `OnceLock`, and every test creates its own textures.

use std::sync::OnceLock;

use rawlab_core::synthetic::{flat_frame, gradient_frame};
use rawlab_core::{DevelopParams, EditRecipe, Orientation, RawFrame, WhiteBalance, render_cpu};

use super::*;

struct Gpu {
    h: Headless,
    p: Pipelines,
}

fn gpu() -> Option<&'static Gpu> {
    static GPU: OnceLock<Option<Gpu>> = OnceLock::new();
    GPU.get_or_init(|| match Headless::new() {
        Ok(h) => {
            let p = Pipelines::new(&h.device);
            Some(Gpu { h, p })
        }
        Err(e) => {
            eprintln!("skipping GPU tests: {e}");
            None
        }
    })
    .as_ref()
}

fn render_gpu(g: &Gpu, frame: &RawFrame, recipe: &EditRecipe) -> (u32, u32, Vec<u8>) {
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, frame).unwrap();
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

fn assert_matches_cpu(frame: &RawFrame, recipe: &EditRecipe) {
    let Some(g) = gpu() else { return };
    let (w, h, gpu_px) = render_gpu(g, frame, recipe);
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
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame).unwrap();
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let (_, _, full) =
        g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
            .unwrap();

    // Render a 64x32 preview into its own texture and read it back.
    let target = create_output_texture(&g.h.device, 64, 32);
    g.p.render(&g.h.device, &g.h.queue, &img, &params, &target);
    let small = read_texture(g, &target);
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
    match GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &f) {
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
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &f).unwrap();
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

fn engine() -> Option<&'static Engine> {
    static ENGINE: OnceLock<Option<Engine>> = OnceLock::new();
    ENGINE.get_or_init(|| Engine::headless().ok()).as_ref()
}

#[test]
fn engine_preview_recreates_only_on_resize() {
    let Some(e) = engine() else { return };
    let frame = gradient_frame(128, 96);
    let img = e.load(&frame).unwrap();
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
    let img = e.load(&frame).unwrap();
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
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame).unwrap();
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
    let img = std::sync::Arc::new(GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame).unwrap());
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
        for px in exporter.join().unwrap() {
            let d = max_diff(&px, &expected);
            assert!(d <= 2, "export picked up preview settings: differs by {d}/255");
        }
    });
}

#[test]
fn resized_export_has_the_requested_size_and_same_look() {
    use rawlab_core::export::{Resize, output_size};
    let Some(e) = engine() else { return };
    let frame = gradient_frame(240, 160);
    let img = e.load(&frame).unwrap();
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
    let img = e.load(&frame).unwrap();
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
fn unfinished_readback_is_retried_then_reported() {
    // Needs no GPU: the retry logic around the export readback.
    let good = vec![10, 20, 30, 255, 40, 50, 60, 255];
    let unfinished = vec![0u8; 8];
    assert!(readback_is_complete(&good));
    assert!(!readback_is_complete(&unfinished));
    assert!(!readback_is_complete(&[1, 2, 3, 255, 1, 2, 3, 254]));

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
    let r = retry_incomplete(|| {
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
    let (_, _, px) = render_gpu(g, &frame, &recipe);
    assert!(px.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
}

/// Experiment for issue 8 (not for main): flood previews without pacing and look at what an
/// unfinished export readback really is. Run with `-- --ignored --nocapture`.
#[test]
#[ignore]
fn readback_experiment() {
    let Some(g) = gpu() else { return };
    let (device, queue) = (&g.h.device, &g.h.queue);
    let frame = gradient_frame(64, 40);
    let img = std::sync::Arc::new(GpuImage::upload(device, queue, &g.p, &frame).unwrap());
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let preview = create_output_texture(device, 32, 20);
    let (w, h) = (64u32, 40u32);
    let padded = 256u32;

    // One export: render + copy, submit, then map after `wait`. Returns (index, pixels ok?).
    let export_once = |mode: &str| -> (u64, bool, String) {
        let target = create_output_texture(device, w, h);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("exp readback"),
            size: (padded * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        let uniform = Pipelines::develop_uniform(&img, &params, &target);
        let binding = DevelopBinding::with_contents(device, &g.p, &img.base, &uniform);
        g.p.encode_pass(&mut enc, &binding, &target);
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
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
        let idx = queue.submit([enc.finish()]);
        let read = |label: &str| -> (bool, String) {
            let slice = readback.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            rx.recv().unwrap().unwrap();
            let data = slice.get_mapped_range().unwrap();
            let ok = data.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
            let zero = data.iter().all(|&b| b == 0);
            let nz = data.iter().filter(|&&b| b != 0).count();
            drop(data);
            readback.unmap();
            (ok, format!("{label}: ok={ok} all_zero={zero} nonzero_bytes={nz}"))
        };
        if mode == "wait_own" {
            device
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(idx.clone()),
                    timeout: None,
                })
                .unwrap();
        }
        let (ok, first) = read("first map");
        if ok {
            return (0, true, first);
        }
        // Unfinished: wait a while and map the same buffer again, with no new GPU work for it.
        std::thread::sleep(std::time::Duration::from_millis(200));
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let (_, second) = read("after 200 ms");
        (0, false, format!("{first}; {second}"))
    };

    for mode in ["plain", "wait_own"] {
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut bad = Vec::new();
        let mut previews = 0u64;
        std::thread::scope(|s| {
            let ex = s.spawn(|| {
                let mut out = Vec::new();
                for i in 0..150 {
                    let (_, ok, msg) = export_once(mode);
                    if !ok {
                        out.push(format!("export {i}: {msg}"));
                    }
                }
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
                out
            });
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                g.p.render(device, queue, &img, &params, &preview);
                previews += 1;
            }
            bad = ex.join().unwrap();
        });
        println!(
            "EXPERIMENT mode={mode} previews={previews} unfinished={}",
            bad.len()
        );
        for b in bad.iter().take(10) {
            println!("EXPERIMENT   {b}");
        }
    }
    println!("EXPERIMENT adapter: {}", g.h.adapter_name);
}

/// Experiment for issue 8: the original unpaced test, run through the real export path
/// without the retry, reporting how many exports came back unfinished.
#[test]
#[ignore]
fn readback_experiment_original() {
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 40);
    let img = std::sync::Arc::new(GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame).unwrap());
    let export_params = DevelopParams::resolve(
        &frame,
        &EditRecipe {
            exposure: 1.0,
            ..Default::default()
        },
    );
    let preview_params = DevelopParams::resolve(
        &frame,
        &EditRecipe {
            exposure: -2.0,
            contrast: 60.0,
            ..Default::default()
        },
    );
    let preview = create_output_texture(&g.h.device, 32, 20);
    std::thread::scope(|s| {
        let exporter = s.spawn(|| {
            (0..20)
                .map(|_| {
                    g.p.render_rgba_once(&g.h.device, &g.h.queue, &img, &export_params, img.display_size())
                        .unwrap()
                        .2
                })
                .collect::<Vec<_>>()
        });
        let mut previews = 0;
        while !exporter.is_finished() {
            g.p.render(&g.h.device, &g.h.queue, &img, &preview_params, &preview);
            previews += 1;
        }
        let out = exporter.join().unwrap();
        let bad: Vec<usize> = (0..out.len())
            .filter(|&i| !readback_is_complete(&out[i]))
            .collect();
        println!("EXPERIMENT original: previews={previews} unfinished exports={bad:?}");
    });
}

#[test]
fn preview_renders_never_queue_more_than_the_limit() {
    let Some(g) = gpu() else { return };
    // A private pipeline set, so other tests' previews do not share the counter.
    let p = Pipelines::new(&g.h.device);
    let frame = gradient_frame(64, 40);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &p, &frame).unwrap();
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let target = create_output_texture(&g.h.device, 64, 40);
    for _ in 0..200 {
        p.render(&g.h.device, &g.h.queue, &img, &params, &target);
        assert!(p.previews_in_flight() <= MAX_PREVIEWS_IN_FLIGHT);
    }
    assert_eq!(p.previews_in_flight(), MAX_PREVIEWS_IN_FLIGHT);
}
