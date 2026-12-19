//! GPU tests for post-crop vignetting and grain against the CPU reference pipeline.

use rawlab_core::recipe::Effects;
use rawlab_core::synthetic::gradient_frame;
use rawlab_core::{Crop, EditRecipe, Orientation};

use super::assert_matches_cpu;

#[test]
fn vignette_matches_cpu_in_every_shape() {
    let frame = gradient_frame(64, 48);
    for (amount, roundness, highlights) in [(-80.0, 0.0, 0.0), (60.0, 100.0, 0.0), (-100.0, -100.0, 70.0)] {
        let r = EditRecipe {
            effects: Effects {
                vignette_amount: amount,
                vignette_roundness: roundness,
                vignette_highlights: highlights,
                vignette_midpoint: 30.0,
                vignette_feather: 20.0,
                ..Effects::default()
            },
            ..EditRecipe::default()
        };
        assert_matches_cpu(&frame, &r);
    }
}

#[test]
fn grain_and_vignette_follow_a_rotated_crop_like_cpu() {
    let mut frame = gradient_frame(64, 48);
    frame.orientation = Orientation::Rotate90;
    let r = EditRecipe {
        effects: Effects {
            vignette_amount: -60.0,
            grain_amount: 80.0,
            grain_size: 60.0,
            grain_roughness: 100.0,
            ..Effects::default()
        },
        crop: Crop {
            left: 0.1,
            top: 0.05,
            right: 0.85,
            bottom: 0.9,
            angle: 4.0,
        },
        ..EditRecipe::default()
    };
    assert_matches_cpu(&frame, &r);
}
