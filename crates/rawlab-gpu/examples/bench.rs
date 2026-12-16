//! Speed benchmark against the budgets in CLAUDE.md.
//!
//!     cargo run --release -p rawlab-gpu --example bench -- [path/to/file.ARW]
//!
//! Without a file it uses a synthetic 24 MP frame (the Sony A7 II size).

use std::time::{Duration, Instant};

use rawlab_core::develop::Demosaic;
use rawlab_core::{DevelopParams, EditRecipe, ProcessVersion, synthetic};
use rawlab_gpu::Engine;

const PREVIEW: (u32, u32) = (2560, 1664); // MacBook Air M2 display, full Retina resolution
const SLIDER_STEPS: usize = 60;
const BUDGET_MS: f64 = 50.0;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn main() -> anyhow::Result<()> {
    let t = Instant::now();
    let frame = match std::env::args().nth(1) {
        Some(path) => rawlab_core::decode_file(&path)?,
        None => synthetic::gradient_frame(6000, 4000),
    };
    let decode = t.elapsed();

    let t = Instant::now();
    let engine = Engine::headless()?;
    let init = t.elapsed();

    let t = Instant::now();
    let image = engine.load(&frame, Demosaic::for_process(ProcessVersion::CURRENT))?;
    engine.wait_idle();
    let upload = t.elapsed();
    let opened_bytes = image.gpu_bytes();

    // Simulate dragging the exposure slider: one render per step, each waited on.
    let (dw, dh) = image.display_size();
    let scale = (PREVIEW.0 as f32 / dw as f32)
        .min(PREVIEW.1 as f32 / dh as f32)
        .min(1.0);
    let size = ((dw as f32 * scale) as u32, (dh as f32 * scale) as u32);
    let mut target = None;
    // The first render with Texture, Clarity or Dehaze builds their guides (once per photo).
    let t = Instant::now();
    let first_local = EditRecipe {
        clarity: 30.0,
        ..Default::default()
    };
    engine.render_preview(
        &image,
        &DevelopParams::resolve(&frame, &first_local),
        &mut target,
        size,
    );
    engine.wait_idle();
    let first_local = t.elapsed();
    let mut times = Vec::with_capacity(SLIDER_STEPS);
    let mut resolve_times = Vec::with_capacity(SLIDER_STEPS);
    for i in 0..SLIDER_STEPS {
        // Worst case: every stage on (local detail, tone, curve, color mixer, vibrance, lens
        // corrections with a lensfun profile). Resolving the recipe (which bakes the curve and
        // the lens tables) is timed too, since the app does it per change.
        let t = Instant::now();
        let mut recipe = EditRecipe {
            exposure: (i as f32 / SLIDER_STEPS as f32) * 2.0 - 1.0,
            shadows: 20.0,
            vibrance: 25.0,
            texture: 20.0,
            clarity: 30.0,
            dehaze: 15.0,
            lens: rawlab_core::LensCorrection {
                profile: true,
                profile_lens: Some(rawlab_core::ProfileLens {
                    maker: "Sony".into(),
                    model: "FE 28-70mm f/3.5-5.6 OSS".into(),
                }),
                remove_ca: true,
                vignetting: 10.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // Ten heal spots, the size of large dust spots, as a retouched photo has.
        if std::env::var_os("RAWLAB_BENCH_NO_SPOTS").is_none() {
            recipe.spots = (0..10)
                .map(|k| rawlab_core::recipe::Spot {
                    at: [0.1 + 0.08 * k as f32, 0.3],
                    source: [0.1 + 0.08 * k as f32, 0.6],
                    radius: 0.04,
                    ..Default::default()
                })
                .collect();
        }
        recipe.hsl[1].saturation = -15.0;
        recipe.tone_curve.lights = 20.0;
        recipe.tone_curve.point = vec![
            rawlab_core::CurvePoint { x: 0.0, y: 0.0 },
            rawlab_core::CurvePoint { x: 64.0, y: 56.0 },
            rawlab_core::CurvePoint { x: 192.0, y: 200.0 },
            rawlab_core::CurvePoint { x: 255.0, y: 255.0 },
        ];
        let r = Instant::now();
        let params = DevelopParams::resolve(&frame, &recipe);
        resolve_times.push(r.elapsed().as_secs_f64() * 1e6);
        engine.render_preview(&image, &params, &mut target, size);
        engine.wait_idle();
        times.push(ms(t.elapsed()));
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let median = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    resolve_times.sort_by(|a, b| a.total_cmp(b));
    let resolve_median = resolve_times[resolve_times.len() / 2];

    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let t = Instant::now();
    let (w, h, px) = engine.render_full_rgba(&image, &params)?;
    let export_render = t.elapsed();
    let path = std::env::temp_dir().join(format!("rawlab-bench-{}.jpg", std::process::id()));
    let t = Instant::now();
    rawlab_core::export::write_jpeg(&path, w, h, &px, rawlab_core::export::PixelLayout::Rgba8, 92)?;
    let encode = t.elapsed();
    let _ = std::fs::remove_file(&path);

    println!("camera            {}", frame.camera_name());
    println!(
        "image             {}x{} ({:.1} MP)",
        frame.width,
        frame.height,
        (frame.width * frame.height) as f64 / 1e6
    );
    println!("GPU               {:.0} ms to open device", ms(init));
    println!("decode            {:.0} ms", ms(decode));
    println!(
        "upload + demosaic {:.0} ms (GPU image {} MB)",
        ms(upload),
        opened_bytes / 1_000_000
    );
    println!(
        "first Clarity use {:.0} ms (builds guides; GPU image now {} MB)",
        ms(first_local),
        image.gpu_bytes() / 1_000_000
    );
    println!(
        "preview {}x{}  median {:.1} ms, p95 {:.1} ms  (budget {BUDGET_MS} ms) {}",
        size.0,
        size.1,
        median,
        p95,
        if p95 <= BUDGET_MS { "PASS" } else { "OVER BUDGET" }
    );
    println!(
        "  of which recipe resolve (bakes the 256-entry curve and lens tables, CPU) median \
         {resolve_median:.0} us; the 6 KB uniform upload is part of the preview time"
    );
    println!(
        "export render     {:.0} ms (full size, with readback)",
        ms(export_render)
    );
    println!("JPEG encode       {:.0} ms", ms(encode));
    Ok(())
}
