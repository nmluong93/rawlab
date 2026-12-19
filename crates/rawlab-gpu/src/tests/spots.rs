//! GPU tests for spot removal against the CPU reference pipeline.

use rawlab_core::recipe::{Dab, LocalAmounts, Mask, MaskShape, Spot, SpotMode};
use rawlab_core::synthetic::{gradient_frame, pattern_frame};
use rawlab_core::{Crop, EditRecipe, Orientation, render_cpu};

use super::{assert_matches_cpu, gpu, lens_frame, render_gpu};

fn spots() -> Vec<Spot> {
    vec![
        Spot {
            mode: SpotMode::Heal,
            at: [0.3, 0.4],
            source: [0.7, 0.6],
            radius: 0.15,
            feather: 0.5,
            opacity: 1.0,
        },
        Spot {
            mode: SpotMode::Clone,
            at: [0.6, 0.3],
            source: [0.4, 0.75],
            radius: 0.1,
            feather: 0.2,
            opacity: 0.8,
        },
    ]
}

#[test]
fn spots_match_cpu() {
    let r = EditRecipe {
        spots: spots(),
        ..EditRecipe::default()
    };
    assert_matches_cpu(&gradient_frame(64, 48), &r);
}

#[test]
fn spots_after_brush_dabs_follow_orientation_and_crop_like_cpu() {
    // A brush mask fills the start of the shared buffer, so the spots must be read after it.
    let brush = Mask {
        refine: Default::default(),
        name: "Brush".into(),
        shape: MaskShape::Brush {
            dabs: vec![Dab {
                at: [0.5, 0.5],
                radius: 0.2,
                feather: 0.5,
                flow: 1.0,
                erase: false,
            }],
        },
        amounts: LocalAmounts {
            exposure: 0.5,
            ..LocalAmounts::default()
        },
    };
    let r = EditRecipe {
        spots: spots(),
        masks: vec![brush],
        crop: Crop {
            left: 0.05,
            top: 0.05,
            right: 0.9,
            bottom: 0.95,
            angle: 3.0,
        },
        ..EditRecipe::default()
    };
    let mut frame = gradient_frame(64, 48);
    frame.orientation = Orientation::Rotate90;
    assert_matches_cpu(&frame, &r);
}

#[test]
fn spots_with_lens_corrections_match_cpu() {
    let mut r = EditRecipe {
        spots: spots(),
        ..EditRecipe::default()
    };
    r.lens.profile = true;
    assert_matches_cpu(&lens_frame(64, 48), &r);
}

#[test]
fn a_healed_dot_disappears_on_the_gpu() {
    let Some(g) = gpu() else { return };
    let frame = pattern_frame(96, 64, |x, y| {
        let dot = (x as f32 - 30.0).hypot(y as f32 - 32.0) < 3.0;
        [if dot { 0.02 } else { 0.25 }; 3]
    });
    let r = EditRecipe {
        spots: vec![Spot {
            mode: SpotMode::Heal,
            at: [30.0 / 96.0, 0.5],
            source: [0.7, 0.5],
            radius: 0.12,
            feather: 0.3,
            opacity: 1.0,
        }],
        ..EditRecipe::default()
    };
    let (w, _, px) = render_gpu(&g, &frame, &r);
    let plain = render_cpu(&frame, &EditRecipe::default());
    let at = |x: u32, y: u32| ((y * w + x) * 4) as usize;
    let around = plain.pixels[((10 * w + 10) * 3) as usize];
    assert!(
        px[at(30, 32)].abs_diff(around) <= 2,
        "{} vs {around}",
        px[at(30, 32)]
    );
}
