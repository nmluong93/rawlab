//! GPU tests for the export color spaces (sRGB, Display P3, Adobe RGB) against the CPU
//! reference pipeline.

use rawlab_core::develop::{Demosaic, OutputSpace};
use rawlab_core::recipe::Effects;
use rawlab_core::synthetic::pattern_frame;
use rawlab_core::{DevelopParams, EditRecipe, RawFrame, render_cpu_in};

use super::{gpu, max_diff};
use crate::image::GpuImage;

/// Saturated colors in blocks, so some lie outside sRGB.
fn colorful() -> RawFrame {
    pattern_frame(48, 32, |x, y| match (x / 12 + y / 16 * 4) % 6 {
        0 => [0.9, 0.05, 0.02],
        1 => [0.03, 0.8, 0.05],
        2 => [0.02, 0.1, 0.9],
        3 => [0.05, 0.7, 0.8],
        4 => [0.5, 0.45, 0.4],
        _ => [0.95, 0.9, 0.85],
    })
}

fn render(frame: &RawFrame, recipe: &EditRecipe, space: OutputSpace) -> Option<Vec<u8>> {
    let g = gpu()?;
    let img = GpuImage::upload(
        &g.h.device,
        &g.h.queue,
        &g.p,
        frame,
        Demosaic::for_process(recipe.process()),
    )
    .unwrap();
    let params = DevelopParams::resolve(frame, recipe).in_space(space);
    Some(
        g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
            .unwrap()
            .2,
    )
}

#[test]
fn every_output_space_matches_cpu_with_and_without_effects() {
    let frame = colorful();
    let plain = EditRecipe {
        saturation: 40.0,
        ..EditRecipe::default()
    };
    let effects = EditRecipe {
        effects: Effects {
            vignette_amount: -60.0,
            vignette_highlights: 50.0,
            grain_amount: 40.0,
            ..Effects::default()
        },
        // Blown highlights under the vignette: they are clamped before it darkens them.
        exposure: 1.5,
        ..plain.clone()
    };
    for recipe in [&plain, &effects] {
        for space in OutputSpace::ALL {
            let Some(px) = render(&frame, recipe, space) else {
                return;
            };
            let d = max_diff(&px, &render_cpu_in(&frame, recipe, space).pixels);
            assert!(d <= 2, "{space:?} differs from the CPU by {d}/255");
        }
    }
}

#[test]
fn srgb_export_renders_exactly_like_the_preview_math() {
    let frame = colorful();
    let r = EditRecipe::default();
    let Some(px) = render(&frame, &r, OutputSpace::Srgb) else {
        return;
    };
    assert!(max_diff(&px, &rawlab_core::render_cpu(&frame, &r).pixels) <= 2);
    let Some(p3) = render(&frame, &r, OutputSpace::DisplayP3) else {
        return;
    };
    assert!(
        max_diff(&p3, &render_cpu_in(&frame, &r, OutputSpace::Srgb).pixels) > 8,
        "P3 encodes differently"
    );
}
