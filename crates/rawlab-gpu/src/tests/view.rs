//! GPU tests for crop, straighten, the zoomed window and the clipping overlay, against the CPU
//! reference pipeline.

use rawlab_core::synthetic::{flat_frame, gradient_frame};
use rawlab_core::{Crop, DevelopParams, EditRecipe, Orientation, ViewOptions, render_cpu_view};

use super::{assert_matches_cpu, current_demosaic, gpu, max_diff, read_texture};
use crate::image::GpuImage;
use crate::pipelines::create_output_texture;

/// Render `view` of `recipe` on the GPU at 1:1 (one target pixel per cropped-picture pixel)
/// and compare with the CPU reference.
fn assert_view_matches_cpu(frame: &rawlab_core::RawFrame, recipe: &EditRecipe, view: &ViewOptions, tol: u8) {
    let Some(g) = gpu() else { return };
    let cpu = render_cpu_view(frame, recipe, view);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(frame, recipe);
    let target = create_output_texture(&g.h.device, cpu.width, cpu.height);
    g.p.render_view(&g.h.device, &g.h.queue, &img, &params, view, &target);
    let px = read_texture(&g, &target);
    let d = max_diff(&px, &cpu.pixels);
    assert!(
        d <= tol,
        "GPU differs from CPU by {d}/255 for {view:?} {:?}",
        recipe.crop
    );
}

#[test]
fn crop_matches_cpu_and_sets_export_size() {
    let frame = gradient_frame(64, 48);
    let recipe = EditRecipe {
        crop: Crop {
            left: 0.25,
            top: 0.25,
            right: 0.75,
            bottom: 1.0,
            angle: 0.0,
        },
        exposure: 0.4,
        ..Default::default()
    };
    assert_matches_cpu(&frame, &recipe);
    let Some(g) = gpu() else { return };
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(&frame, &recipe);
    let (w, h, _) =
        g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
            .unwrap();
    assert_eq!((w, h), (32, 36));
}

#[test]
fn straightened_crop_matches_cpu_in_every_orientation() {
    for o in [
        Orientation::Normal,
        Orientation::Rotate90,
        Orientation::FlipHorizontal,
    ] {
        let mut frame = gradient_frame(60, 40);
        frame.orientation = o;
        let recipe = EditRecipe {
            crop: Crop {
                left: 0.1,
                top: 0.1,
                right: 0.9,
                bottom: 0.9,
                angle: 7.0,
            },
            ..Default::default()
        };
        // Bilinear weights are quantized on the GPU; a smooth gradient keeps that within 2.
        assert_view_matches_cpu(&frame, &recipe, &ViewOptions::default(), 2);
    }
}

#[test]
fn zoomed_window_matches_cpu() {
    let frame = gradient_frame(64, 48);
    let view = ViewOptions {
        window: [0.5, 0.25, 1.0, 0.75],
        show_clipping: false,
    };
    assert_view_matches_cpu(&frame, &EditRecipe::default(), &view, 2);
    // Zooming into a cropped picture shows the crop's part.
    let cropped = EditRecipe {
        crop: Crop {
            left: 0.5,
            top: 0.0,
            right: 1.0,
            bottom: 0.5,
            angle: 0.0,
        },
        ..Default::default()
    };
    assert_view_matches_cpu(&frame, &cropped, &view, 2);
}

#[test]
fn clipping_overlay_matches_cpu() {
    let view = ViewOptions {
        show_clipping: true,
        ..Default::default()
    };
    // Bright enough to clip the top of the gradient, dark enough to crush its bottom.
    let recipe = EditRecipe {
        exposure: 1.5,
        blacks: -100.0,
        ..Default::default()
    };
    assert_view_matches_cpu(&gradient_frame(64, 48), &recipe, &view, 2);
    // A fully blown frame is all red.
    let Some(g) = gpu() else { return };
    let frame = flat_frame(16, 16, [1.0; 3]);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let blown = EditRecipe {
        exposure: 3.0,
        ..Default::default()
    };
    let params = DevelopParams::resolve(&frame, &blown);
    let target = create_output_texture(&g.h.device, 16, 16);
    g.p.render_view(&g.h.device, &g.h.queue, &img, &params, &view, &target);
    let px = read_texture(&g, &target);
    assert!(px.as_chunks::<4>().0.iter().all(|p| *p == [255, 0, 0, 255]));
}

#[test]
fn export_never_shows_the_clipping_overlay() {
    let Some(g) = gpu() else { return };
    let frame = flat_frame(16, 16, [1.0; 3]);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let params = DevelopParams::resolve(&frame, &EditRecipe::default());
    let (_, _, px) =
        g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &params)
            .unwrap();
    assert!(px.as_chunks::<4>().0.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
}
