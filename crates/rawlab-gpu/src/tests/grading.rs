//! GPU tests for Color Grading and Calibration against the CPU reference pipeline.

use rawlab_core::recipe::{ColorGrading, GradeWheel};
use rawlab_core::synthetic::gradient_frame;
use rawlab_core::{EditRecipe, render_cpu};

use super::{assert_matches_cpu, gpu, render_gpu};

fn wheel(hue: f32, saturation: f32, luminance: f32) -> GradeWheel {
    GradeWheel {
        hue,
        saturation,
        luminance,
    }
}

#[test]
fn color_grading_matches_cpu() {
    let frame = gradient_frame(64, 48);
    let r = EditRecipe {
        color_grading: ColorGrading {
            shadows: wheel(220.0, 80.0, 30.0),
            midtones: wheel(30.0, 40.0, -20.0),
            highlights: wheel(60.0, 100.0, 10.0),
            global: wheel(300.0, 20.0, 5.0),
            blending: 80.0,
            balance: -40.0,
        },
        ..EditRecipe::default()
    };
    assert_matches_cpu(&frame, &r);
    // Extreme blending and balance, one wheel at full strength.
    let r = EditRecipe {
        color_grading: ColorGrading {
            highlights: wheel(359.0, 100.0, -100.0),
            blending: 0.0,
            balance: 100.0,
            ..ColorGrading::default()
        },
        ..EditRecipe::default()
    };
    assert_matches_cpu(&frame, &r);
}

#[test]
fn color_grading_tints_the_gpu_render() {
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 48);
    let plain = render_cpu(&frame, &EditRecipe::default());
    let r = EditRecipe {
        color_grading: ColorGrading {
            global: wheel(240.0, 100.0, 0.0),
            ..ColorGrading::default()
        },
        ..EditRecipe::default()
    };
    let (_, _, px) = render_gpu(&g, &frame, &r);
    let blue = |p: &[u8]| p.chunks(4).map(|c| c[2] as f32 - c[0] as f32).sum::<f32>();
    let plain_blue = plain
        .pixels
        .chunks(3)
        .map(|c| c[2] as f32 - c[0] as f32)
        .sum::<f32>();
    assert!(
        blue(&px) > plain_blue,
        "a blue global wheel makes the render bluer"
    );
}

#[test]
fn calibration_matches_cpu() {
    let frame = gradient_frame(64, 48);
    let r = EditRecipe {
        calibration: rawlab_core::recipe::Calibration {
            shadows_tint: 60.0,
            red_hue: 70.0,
            red_saturation: -40.0,
            green_hue: -50.0,
            green_saturation: 80.0,
            blue_hue: 30.0,
            blue_saturation: -100.0,
        },
        ..EditRecipe::default()
    };
    assert_matches_cpu(&frame, &r);
    // The shadows tint together with grading wheels.
    let r = EditRecipe {
        calibration: rawlab_core::recipe::Calibration {
            shadows_tint: -100.0,
            ..Default::default()
        },
        color_grading: ColorGrading {
            shadows: wheel(120.0, 50.0, 20.0),
            ..ColorGrading::default()
        },
        ..EditRecipe::default()
    };
    assert_matches_cpu(&frame, &r);
}
