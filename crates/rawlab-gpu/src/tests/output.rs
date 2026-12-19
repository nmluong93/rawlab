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

#[test]
fn a_16_bit_render_matches_the_8_bit_one_and_the_cpu_with_finer_steps() {
    let Some(g) = gpu() else { return };
    // An odd width, so every readback row is padded (37 x 4 and 37 x 8 bytes are not
    // multiples of 256).
    let frame = rawlab_core::synthetic::gradient_frame(37, 40);
    let r = EditRecipe {
        effects: Effects {
            vignette_amount: -40.0,
            ..Effects::default()
        },
        ..EditRecipe::default()
    };
    let img = GpuImage::upload(
        &g.h.device,
        &g.h.queue,
        &g.p,
        &frame,
        Demosaic::for_process(r.process()),
    )
    .unwrap();
    let params = DevelopParams::resolve(&frame, &r).in_space(OutputSpace::AdobeRgb);
    let size = params.output_size;
    let (w8, h8, px8) =
        g.p.render_rgba(&g.h.device, &g.h.queue, &img, &params, size)
            .unwrap();
    let (w16, h16, px16) =
        g.p.render_rgba16(&g.h.device, &g.h.queue, &img, &params, size)
            .unwrap();
    assert_eq!((w8, h8), (w16, h16));
    assert_eq!(px8.len(), px16.len());
    for (a, b) in px8.iter().zip(&px16) {
        assert!(
            (*a as f32 - *b as f32 / 257.0).abs() <= 1.0,
            "8-bit {a}, 16-bit {b}"
        );
    }
    assert!(px16.as_chunks::<4>().0.iter().all(|p| p[3] == u16::MAX), "opaque");
    // Read back in bands of 3 rows (37 px x 8 bytes, padded to 512): the same pixels.
    let (_, _, banded) =
        g.p.render_rgba16_in_bands(&g.h.device, &g.h.queue, &img, &params, 3 * 512)
            .unwrap();
    assert_eq!(banded, px16);
    // Against the CPU reference too, at 8-bit precision.
    let cpu = render_cpu_in(&frame, &r, OutputSpace::AdobeRgb).pixels;
    let cpu_rgba: Vec<u8> = cpu
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 255])
        .collect();
    for (c, b) in cpu_rgba.iter().zip(&px16) {
        assert!(
            (*c as f32 - *b as f32 / 257.0).abs() <= 2.0,
            "cpu {c}, 16-bit {b}"
        );
    }
    // 16 bits keep steps that 8 bits round together.
    let distinct = |v: Vec<u32>| v.into_iter().collect::<std::collections::BTreeSet<_>>().len();
    let reds8 = distinct(px8.as_chunks::<4>().0.iter().map(|p| p[0] as u32).collect());
    let reds16 = distinct(px16.as_chunks::<4>().0.iter().map(|p| p[0] as u32).collect());
    assert!(reds16 > reds8, "{reds16} 16-bit levels, {reds8} 8-bit levels");
}
