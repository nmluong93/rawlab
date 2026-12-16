//! GPU tests of local Highlights and Shadows (process version 5) and the bilateral tone
//! guide against the CPU reference.

use rawlab_core::synthetic::pattern_frame;
use rawlab_core::{DevelopParams, EditRecipe};

use super::*;

/// Dark and bright bands with fine texture, so the tone guide has strong edges to keep and
/// ripple to smooth.
fn banded(w: u32, h: u32, band: u32) -> RawFrame {
    pattern_frame(w, h, |x, y| {
        let level = if (x / band).is_multiple_of(2) { 0.03 } else { 0.5 };
        let ripple = if (x / 2 + y).is_multiple_of(2) { 1.12 } else { 0.9 };
        let v = level * ripple * (0.8 + 0.4 * y as f32 / h as f32);
        [v * 1.1, v, v * 0.8]
    })
}

#[test]
fn local_highlights_and_shadows_match_cpu() {
    let frame = banded(96, 64, 24);
    for (highlights, shadows) in [(-100.0, 0.0), (0.0, 100.0), (70.0, -60.0), (-40.0, 80.0)] {
        assert_matches_cpu(
            &frame,
            &EditRecipe {
                highlights,
                shadows,
                ..Default::default()
            },
        );
    }
}

#[test]
fn local_highlights_and_shadows_follow_orientation_and_mix_with_clarity() {
    let mut frame = banded(72, 40, 18);
    for o in [Orientation::Rotate90, Orientation::Rotate270] {
        frame.orientation = o;
        assert_matches_cpu(
            &frame,
            &EditRecipe {
                highlights: -80.0,
                shadows: 60.0,
                clarity: 40.0,
                ..Default::default()
            },
        );
    }
}

#[test]
fn local_highlights_and_shadows_match_cpu_with_large_guide_blocks() {
    // Wide enough that the tone guide averages 8 px blocks and the bilateral blur uses its
    // full radius.
    let Some(g) = gpu() else { return };
    let (w, h) = (4200, 64);
    assert_eq!(rawlab_core::local::guide_blocks(w, h).0, 8);
    let frame = banded(w, h, 400);
    let base = render_gpu(&g, &frame, &EditRecipe::default()).2;
    let r = EditRecipe {
        highlights: -100.0,
        shadows: 100.0,
        ..Default::default()
    };
    assert_matches_cpu(&frame, &r);
    let px = render_gpu(&g, &frame, &r).2;
    let changed = px.iter().zip(&base).filter(|(a, b)| a.abs_diff(**b) > 3).count();
    assert!(changed > px.len() / 4, "changed only {changed} values");
}

#[test]
fn version_4_highlights_and_shadows_stay_global_and_build_no_guides() {
    let Some(g) = gpu() else { return };
    let frame = banded(64, 40, 16);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, current_demosaic()).unwrap();
    let r = EditRecipe {
        process_version: 4,
        highlights: -100.0,
        shadows: 100.0,
        ..Default::default()
    };
    let (_, _, px) =
        g.p.render_full_rgba(&g.h.device, &g.h.queue, &img, &DevelopParams::resolve(&frame, &r))
            .unwrap();
    assert!(!img.has_guides());
    assert!(max_diff(&px, &render_cpu(&frame, &r).pixels) <= 2);
    // Version 5 builds them, the tone guide at the clarity guide's size.
    let v5 = EditRecipe {
        process_version: 5,
        ..r
    };
    g.p.render_full_rgba(
        &g.h.device,
        &g.h.queue,
        &img,
        &DevelopParams::resolve(&frame, &v5),
    )
    .unwrap();
    let t = &img.local_textures(&g.h.device, &g.h.queue, &g.p).guides;
    assert_eq!(
        (t.tone.width(), t.tone.height()),
        (t.clarity.width(), t.clarity.height())
    );
}
