//! GPU tests for sharpening and noise reduction against the CPU reference pipeline.

use rawlab_core::synthetic::{flat_frame, pattern_frame};
use rawlab_core::{EditRecipe, NoiseReduction, Orientation, Sharpening};

use super::{assert_matches_cpu, lens_frame};

/// A frame with detail and some pseudo-random noise, so every part of the stage has work.
fn textured_frame() -> rawlab_core::RawFrame {
    pattern_frame(48, 40, |x, y| {
        let n = (((x * 31 + y * 17) * 7919) % 17) as f32 / 17.0 - 0.5;
        let stripe = if (x / 6) % 2 == 0 { 0.15 } else { 0.0 };
        let base = 0.15 + 0.4 * x as f32 / 48.0;
        [
            base + stripe + 0.03 * n,
            base + stripe - 0.02 * n,
            base + stripe + 0.04 * n,
        ]
    })
}

#[test]
fn sharpening_matches_cpu() {
    for radius in [1.0, 1.7] {
        let r = EditRecipe {
            sharpening: Sharpening {
                amount: 120.0,
                radius,
                detail: 60.0,
                masking: 30.0,
            },
            ..Default::default()
        };
        assert_matches_cpu(&textured_frame(), &r);
    }
}

#[test]
fn noise_reduction_matches_cpu() {
    let r = EditRecipe {
        noise_reduction: NoiseReduction {
            luminance: 60.0,
            luminance_detail: 30.0,
            luminance_contrast: 40.0,
            color: 70.0,
            color_detail: 40.0,
            color_smoothness: 60.0,
        },
        ..Default::default()
    };
    assert_matches_cpu(&textured_frame(), &r);
}

#[test]
fn single_scale_noise_reduction_of_version_5_matches_cpu() {
    let r = EditRecipe {
        process_version: 5,
        noise_reduction: NoiseReduction {
            luminance: 60.0,
            color: 70.0,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_matches_cpu(&textured_frame(), &r);
}

#[test]
fn two_scale_noise_reduction_matches_cpu_on_color_blotches() {
    // Color noise in 4x4 blotches, larger than the 5x5 filter evens out, and brightness noise
    // in 2x2 blocks.
    let f = pattern_frame(64, 48, |x, y| {
        let n = ((((x / 4) * 7 + (y / 4) * 13) * 7919) % 11) as f32 / 11.0 - 0.5;
        let l = ((((x / 2) * 5 + (y / 2) * 11) * 7919) % 13) as f32 / 13.0 - 0.5;
        let edge = if x > 40 { 0.2 } else { 0.0 };
        [0.3 + 0.08 * n + edge, 0.3, 0.3 - 0.08 * n].map(|c| c + 0.12 * l)
    });
    let r = EditRecipe {
        noise_reduction: NoiseReduction {
            luminance: 100.0,
            luminance_detail: 0.0,
            color: 90.0,
            color_detail: 30.0,
            color_smoothness: 80.0,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(r.process(), rawlab_core::recipe::ProcessVersion::V6);
    assert_matches_cpu(&f, &r);
    let v5 = EditRecipe {
        process_version: 5,
        ..r.clone()
    };
    assert_ne!(
        rawlab_core::render_cpu(&f, &r).pixels,
        rawlab_core::render_cpu(&f, &v5).pixels,
        "version 6 evens out more"
    );
}

#[test]
fn detail_follows_orientation_and_mixes_with_lens_and_local_controls() {
    let r = EditRecipe {
        sharpening: Sharpening {
            amount: 80.0,
            ..Default::default()
        },
        noise_reduction: NoiseReduction {
            luminance: 30.0,
            color: 30.0,
            ..Default::default()
        },
        clarity: 30.0,
        ..Default::default()
    };
    let mut f = textured_frame();
    f.orientation = Orientation::Rotate90;
    assert_matches_cpu(&f, &r);
    let lens = EditRecipe {
        lens: rawlab_core::LensCorrection {
            profile: true,
            ..Default::default()
        },
        ..r
    };
    assert_matches_cpu(&lens_frame(64, 48), &lens);
}

#[test]
fn flat_image_is_unchanged_by_detail() {
    let f = flat_frame(32, 24, [0.3, 0.4, 0.5]);
    let r = EditRecipe {
        sharpening: Sharpening {
            amount: 150.0,
            ..Default::default()
        },
        noise_reduction: NoiseReduction {
            luminance: 100.0,
            color: 100.0,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        rawlab_core::render_cpu(&f, &r).pixels,
        rawlab_core::render_cpu(&f, &EditRecipe::default()).pixels
    );
    assert_matches_cpu(&f, &r);
}
