//! GPU tests for local adjustments (masks) against the CPU reference pipeline.

use rawlab_core::recipe::{Dab, LocalAmounts, Mask, MaskRange, MaskRefine, MaskShape};
use rawlab_core::synthetic::gradient_frame;
use rawlab_core::{Crop, EditRecipe, Orientation, render_cpu};

use super::{assert_matches_cpu, gpu, lens_frame, render_gpu};

fn amounts() -> LocalAmounts {
    LocalAmounts {
        exposure: 0.8,
        contrast: 30.0,
        temperature: 25.0,
        tint: -15.0,
        saturation: 40.0,
        ..LocalAmounts::default()
    }
}

fn masks() -> Vec<Mask> {
    let dab = |x: f32, erase| Dab {
        at: [x, 0.5],
        radius: 0.15,
        feather: 0.6,
        flow: 0.8,
        erase,
    };
    vec![
        Mask {
            refine: Default::default(),
            name: "Sky".into(),
            shape: MaskShape::Linear {
                start: [0.2, 0.1],
                end: [0.4, 0.7],
            },
            amounts: amounts(),
        },
        Mask {
            refine: Default::default(),
            name: "Face".into(),
            shape: MaskShape::Radial {
                centre: [0.6, 0.4],
                radius: [0.3, 0.2],
                angle: 25.0,
                feather: 0.5,
                invert: true,
            },
            amounts: LocalAmounts {
                exposure: -0.6,
                saturation: -30.0,
                ..LocalAmounts::default()
            },
        },
        Mask {
            refine: Default::default(),
            name: "Brush".into(),
            shape: MaskShape::Brush {
                dabs: vec![dab(0.3, false), dab(0.5, false), dab(0.45, true)],
            },
            amounts: LocalAmounts {
                exposure: 1.2,
                temperature: -40.0,
                ..LocalAmounts::default()
            },
        },
    ]
}

#[test]
fn masks_match_cpu() {
    let r = EditRecipe {
        masks: masks(),
        ..EditRecipe::default()
    };
    assert_matches_cpu(&gradient_frame(64, 48), &r);
}

#[test]
fn mask_amount_and_ranges_match_cpu() {
    let mut m = masks();
    m[0].refine = MaskRefine {
        amount: 60.0,
        range: MaskRange::Luminance {
            low: 30.0,
            high: 70.0,
            smoothness: 40.0,
        },
    };
    m[1].refine = MaskRefine {
        amount: 100.0,
        range: MaskRange::Color {
            hue: 40.0,
            width: 50.0,
        },
    };
    m[2].refine.amount = 35.0;
    let r = EditRecipe {
        masks: m,
        ..EditRecipe::default()
    };
    assert_matches_cpu(&gradient_frame(64, 48), &r);
}

#[test]
fn mask_tones_and_detail_match_cpu() {
    let mut m = masks();
    m[0].amounts = LocalAmounts {
        highlights: -70.0,
        shadows: 60.0,
        clarity: 80.0,
        ..LocalAmounts::default()
    };
    m[1].amounts = LocalAmounts {
        texture: 70.0,
        dehaze: 60.0,
        ..LocalAmounts::default()
    };
    m[2].amounts = LocalAmounts {
        dehaze: -50.0,
        shadows: -40.0,
        ..LocalAmounts::default()
    };
    let r = EditRecipe {
        masks: m,
        ..EditRecipe::default()
    };
    assert_matches_cpu(&gradient_frame(64, 48), &r);
}

#[test]
fn masks_follow_orientation_and_crop_like_cpu() {
    let r = EditRecipe {
        masks: masks(),
        crop: Crop {
            left: 0.1,
            top: 0.05,
            right: 0.85,
            bottom: 0.9,
            angle: 4.0,
        },
        ..EditRecipe::default()
    };
    let mut frame = lens_frame(64, 48);
    frame.orientation = Orientation::Rotate90;
    assert_matches_cpu(&frame, &r);
}

#[test]
fn a_mask_changes_only_where_it_covers() {
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 48);
    let r = EditRecipe {
        masks: vec![Mask {
            refine: Default::default(),
            name: "Top".into(),
            shape: MaskShape::Linear {
                start: [0.5, 0.2],
                end: [0.5, 0.4],
            },
            amounts: LocalAmounts {
                exposure: 1.0,
                ..LocalAmounts::default()
            },
        }],
        ..EditRecipe::default()
    };
    let (w, _, masked) = render_gpu(&g, &frame, &r);
    let plain = render_cpu(&frame, &EditRecipe::default());
    let at = |y: u32, x: u32| ((y * w + x) * 4) as usize;
    let cpu_at = |y: u32, x: u32| ((y * w + x) * 3) as usize;
    assert!(
        masked[at(2, 32) + 1] > plain.pixels[cpu_at(2, 32) + 1] + 10,
        "top brighter"
    );
    assert!(
        masked[at(45, 32) + 1].abs_diff(plain.pixels[cpu_at(45, 32) + 1]) <= 2,
        "bottom unchanged"
    );
}
