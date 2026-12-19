//! Recipe tests: JSON round trips, defaults for missing fields, clamping, versions.

use super::*;

#[test]
fn json_roundtrip() {
    let r = EditRecipe {
        exposure: 0.7,
        shadows: 35.0,
        white_balance: WhiteBalance::Custom {
            temperature: 5200.0,
            tint: 8.0,
        },
        ..Default::default()
    };
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
}

#[test]
fn missing_fields_take_defaults() {
    let r = EditRecipe::from_json(r#"{"exposure": 1.5}"#).unwrap();
    assert_eq!(r.exposure, 1.5);
    assert_eq!(r.process_version, CURRENT_PROCESS_VERSION);
    assert_eq!(r.white_balance, WhiteBalance::AsShot);
}

#[test]
fn clamps_to_slider_ranges() {
    let r = EditRecipe {
        exposure: 9.0,
        contrast: -300.0,
        ..Default::default()
    }
    .clamped();
    assert_eq!(r.exposure, 5.0);
    assert_eq!(r.contrast, -100.0);
}

#[test]
fn new_panels_roundtrip_and_default_when_missing() {
    let mut r = EditRecipe {
        vibrance: 30.0,
        saturation: -10.0,
        ..Default::default()
    };
    r.hsl[1] = HslBand {
        hue: -20.0,
        saturation: 15.0,
        luminance: 5.0,
    };
    r.tone_curve.lights = 25.0;
    r.tone_curve.point = vec![
        CurvePoint { x: 0.0, y: 10.0 },
        CurvePoint { x: 128.0, y: 140.0 },
        CurvePoint { x: 255.0, y: 250.0 },
    ];
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);

    // A step 1 recipe has none of the new fields and must load with neutral values.
    let old = EditRecipe::from_json(r#"{"process_version": 1, "exposure": 0.5}"#).unwrap();
    assert_eq!(old.hsl, [HslBand::default(); 8]);
    assert_eq!(old.tone_curve, ToneCurve::default());
    assert_eq!((old.vibrance, old.saturation), (0.0, 0.0));
}

#[test]
fn process_version_numbers_round_trip() {
    assert_eq!(ProcessVersion::from_number(1), Some(ProcessVersion::V1));
    assert_eq!(ProcessVersion::from_number(2), Some(ProcessVersion::V2));
    assert_eq!(ProcessVersion::from_number(3), Some(ProcessVersion::V3));
    assert_eq!(ProcessVersion::from_number(4), Some(ProcessVersion::V4));
    assert_eq!(ProcessVersion::from_number(5), Some(ProcessVersion::V5));
    assert_eq!(ProcessVersion::from_number(6), Some(ProcessVersion::V6));
    assert_eq!(ProcessVersion::CURRENT, ProcessVersion::V6);
    assert!(ProcessVersion::V6.two_scale_noise_reduction());
    assert!(!ProcessVersion::V5.two_scale_noise_reduction());
    // A stored version 1 recipe stays version 1.
    let old = EditRecipe::from_json(r#"{"process_version": 1, "blacks": -40}"#).unwrap();
    assert_eq!(old.process(), ProcessVersion::V1);
    assert_eq!(ProcessVersion::CURRENT.number(), CURRENT_PROCESS_VERSION);
    assert_eq!(EditRecipe::default().process(), ProcessVersion::CURRENT);
    let future = EditRecipe {
        process_version: 99,
        ..Default::default()
    };
    assert_eq!(future.process(), ProcessVersion::CURRENT);
}

#[test]
fn unknown_process_versions_are_refused() {
    for v in [0, CURRENT_PROCESS_VERSION + 1, 99] {
        let json = format!(r#"{{"process_version": {v}}}"#);
        assert!(
            matches!(EditRecipe::from_json(&json), Err(RecipeError::UnsupportedVersion(x)) if x == v),
            "{v}"
        );
    }
    assert!(matches!(EditRecipe::from_json("{"), Err(RecipeError::Json(_))));
}

#[test]
fn clamps_new_panels() {
    let mut r = EditRecipe {
        vibrance: 500.0,
        clarity: -300.0,
        dehaze: 101.0,
        ..Default::default()
    };
    r.hsl[7].hue = -250.0;
    r.tone_curve.split_shadows = -10.0;
    r.tone_curve.point = vec![CurvePoint { x: -5.0, y: 400.0 }];
    let c = r.clamped();
    assert_eq!(c.vibrance, 100.0);
    assert_eq!((c.clarity, c.dehaze), (-100.0, 100.0));
    assert_eq!(c.hsl[7].hue, -100.0);
    assert_eq!(c.tone_curve.split_shadows, limits::SPLIT.0);
    assert_eq!(c.tone_curve.point[0], CurvePoint { x: 0.0, y: 255.0 });
}

#[test]
fn lens_corrections_roundtrip_default_and_clamp() {
    let mut r = EditRecipe {
        lens: LensCorrection {
            profile: true,
            profile_lens: Some(ProfileLens {
                maker: "Sony".into(),
                model: "FE 28-70mm f/3.5-5.6 OSS".into(),
            }),
            profile_distortion: 150.0,
            profile_vignetting: 0.0,
            remove_ca: true,
            distortion: -20.0,
            vignetting: 35.0,
            vignette_midpoint: 70.0,
        },
        ..Default::default()
    };
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);

    // Recipes from before lens corrections load with everything off.
    let old = EditRecipe::from_json(r#"{"process_version": 1, "exposure": 0.5}"#).unwrap();
    assert_eq!(old.lens, LensCorrection::default());
    assert!(!old.lens.profile && !old.lens.remove_ca);
    // A partial lens object keeps the other defaults.
    let partial = EditRecipe::from_json(r#"{"lens": {"profile": true}}"#).unwrap();
    assert_eq!(partial.lens.profile_distortion, 100.0);
    assert_eq!(partial.lens.vignette_midpoint, 50.0);

    r.lens.profile_distortion = 500.0;
    r.lens.distortion = -300.0;
    r.lens.vignette_midpoint = f32::NAN;
    let c = r.clamped();
    assert_eq!(c.lens.profile_distortion, limits::LENS_AMOUNT.1);
    assert_eq!(c.lens.distortion, -100.0);
    assert_eq!(c.lens.vignette_midpoint, 50.0);
}

#[test]
fn non_finite_values_become_neutral() {
    let mut r = EditRecipe {
        exposure: f32::NAN,
        contrast: f32::INFINITY,
        saturation: f32::NEG_INFINITY,
        white_balance: WhiteBalance::Custom {
            temperature: f32::NAN,
            tint: 0.0,
        },
        ..Default::default()
    };
    r.hsl[2].luminance = f32::NAN;
    r.tone_curve.split_midtones = f32::NAN;
    r.tone_curve.lights = f32::NAN;
    r.tone_curve.point = vec![
        CurvePoint { x: 0.0, y: 0.0 },
        CurvePoint { x: f32::NAN, y: 30.0 },
        CurvePoint { x: 255.0, y: 255.0 },
    ];
    let c = r.clamped();
    assert_eq!(c.exposure, 0.0);
    assert_eq!(c.contrast, 0.0);
    assert_eq!(c.saturation, 0.0);
    assert_eq!(c.white_balance, WhiteBalance::AsShot);
    assert_eq!(c.hsl[2].luminance, 0.0);
    assert_eq!(c.tone_curve.split_midtones, ToneCurve::default().split_midtones);
    assert_eq!(c.tone_curve.lights, 0.0);
    assert_eq!(c.tone_curve.point.len(), 2, "the NaN point is dropped");
    // And the result renders without NaN anywhere in the curve table.
    let lut = crate::curve::bake(&c.tone_curve);
    assert!(lut.iter().flatten().all(|v| v.is_finite()));
}

#[test]
fn crop_and_detail_default_when_missing_and_round_trip() {
    let old = EditRecipe::from_json(r#"{"process_version": 1, "exposure": 0.5}"#).unwrap();
    assert!(old.crop.is_identity());
    assert_eq!(old.sharpening, Sharpening::default());
    assert_eq!(old.noise_reduction, NoiseReduction::default());
    // Defaults change nothing: no sharpening, no noise reduction.
    assert_eq!(old.sharpening.amount, 0.0);
    assert_eq!(
        (old.noise_reduction.luminance, old.noise_reduction.color),
        (0.0, 0.0)
    );

    let r = EditRecipe {
        crop: Crop {
            left: 0.1,
            top: 0.2,
            right: 0.8,
            bottom: 0.9,
            angle: -3.5,
        },
        sharpening: Sharpening {
            amount: 60.0,
            radius: 1.4,
            detail: 30.0,
            masking: 20.0,
        },
        noise_reduction: NoiseReduction {
            luminance: 25.0,
            color: 40.0,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
}

#[test]
fn clamps_crop_and_detail() {
    let r = EditRecipe {
        crop: Crop {
            left: -0.5,
            top: 0.2,
            right: 1.5,
            bottom: 0.9,
            angle: 80.0,
        },
        sharpening: Sharpening {
            amount: 500.0,
            radius: 0.0,
            detail: f32::NAN,
            masking: -3.0,
        },
        noise_reduction: NoiseReduction {
            luminance: 140.0,
            color: f32::INFINITY,
            ..Default::default()
        },
        ..Default::default()
    }
    .clamped();
    assert_eq!((r.crop.left, r.crop.right, r.crop.angle), (0.0, 1.0, 45.0));
    assert_eq!((r.crop.top, r.crop.bottom), (0.2, 0.9));
    assert_eq!(r.sharpening.amount, 150.0);
    assert_eq!(r.sharpening.radius, 0.5);
    assert_eq!(r.sharpening.detail, Sharpening::default().detail);
    assert_eq!(r.sharpening.masking, 0.0);
    assert_eq!(r.noise_reduction.luminance, 100.0);
    assert_eq!(r.noise_reduction.color, 0.0);
}

#[test]
fn inverted_or_tiny_crop_becomes_full_frame() {
    let inverted = Crop {
        left: 0.8,
        right: 0.2,
        angle: 5.0,
        ..Default::default()
    }
    .clamped();
    assert_eq!(
        inverted,
        Crop {
            angle: 5.0,
            ..Default::default()
        }
    );
    let tiny = Crop {
        top: 0.5,
        bottom: 0.5 + MIN_CROP_SIDE / 10.0,
        ..Default::default()
    }
    .clamped();
    assert!(tiny.is_identity());
    let nan = Crop {
        left: f32::NAN,
        ..Default::default()
    }
    .clamped();
    assert!(nan.is_identity());
}

#[test]
fn masks_default_to_none_and_round_trip() {
    let old = EditRecipe::from_json(r#"{"process_version": 1, "exposure": 0.5}"#).unwrap();
    assert!(old.masks.is_empty());
    let r = EditRecipe {
        masks: vec![Mask {
            refine: Default::default(),
            name: "Sky".into(),
            shape: MaskShape::Radial {
                centre: [0.4, 0.3],
                radius: [0.2, 0.1],
                angle: 15.0,
                feather: 0.4,
                invert: false,
            },
            amounts: LocalAmounts {
                exposure: -0.5,
                saturation: 20.0,
                ..LocalAmounts::default()
            },
        }],
        ..Default::default()
    };
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    assert_eq!(r.clamped(), r);
}

#[test]
fn profile_defaults_to_standard_but_old_recipes_keep_the_camera_matrix() {
    assert_eq!(EditRecipe::default().profile, Profile::Standard);
    // Stored before profiles existed: render as it was edited.
    let old = EditRecipe::from_json(r#"{"process_version": 3, "exposure": 0.5}"#).unwrap();
    assert_eq!(old.profile, Profile::CameraMatrix);
    let r = EditRecipe {
        profile: Profile::CameraMatrix,
        ..Default::default()
    };
    assert!(r.to_json().contains(r#""profile": "camera_matrix""#));
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    assert_eq!(r.clamped().profile, Profile::CameraMatrix);
}

#[test]
fn profile_is_its_own_copy_settings_group() {
    let from = EditRecipe {
        profile: Profile::CameraMatrix,
        exposure: 1.0,
        ..Default::default()
    };
    let onto = EditRecipe::default();
    let copied = copy_settings(&from, &onto, &[SettingGroup::Profile]);
    assert_eq!(copied.profile, Profile::CameraMatrix);
    assert_eq!(copied.exposure, 0.0);
    assert!(SettingGroup::default_selection().contains(&SettingGroup::Profile));
    assert_eq!(SettingGroup::Profile.label(), "Profile");
}

#[test]
fn a_dcp_profile_is_stored_by_name() {
    let r = EditRecipe {
        profile: Profile::Dcp {
            name: "Camera Vivid".into(),
        },
        ..Default::default()
    };
    assert!(r.to_json().contains("Camera Vivid"));
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    assert_eq!(r.profile.label(), "Camera Vivid");
}

#[test]
fn spots_default_to_none_round_trip_and_are_clamped() {
    let old = EditRecipe::from_json(r#"{"process_version": 4, "exposure": 0.5}"#).unwrap();
    assert!(old.spots.is_empty());
    let r = EditRecipe {
        spots: vec![Spot {
            mode: SpotMode::Clone,
            at: [0.2, 0.3],
            source: [0.4, 0.5],
            radius: 0.03,
            feather: 0.4,
            opacity: 0.9,
        }],
        ..Default::default()
    };
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    let wild = EditRecipe {
        spots: vec![Spot {
            radius: 9.0,
            ..Spot::default()
        }],
        ..Default::default()
    };
    assert_eq!(wild.clamped().spots[0].radius, spot_limits::RADIUS.1);
}

#[test]
fn color_grading_defaults_when_missing_round_trips_and_is_clamped() {
    let old = EditRecipe::from_json(r#"{"process_version": 5, "exposure": 0.5}"#).unwrap();
    assert_eq!(old.color_grading, crate::recipe::ColorGrading::default());
    let mut r = EditRecipe::default();
    r.color_grading.highlights.hue = 45.0;
    r.color_grading.highlights.saturation = 30.0;
    r.color_grading.balance = -20.0;
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    r.color_grading.global.luminance = 500.0;
    assert_eq!(r.clamped().color_grading.global.luminance, 100.0);
}

#[test]
fn calibration_defaults_when_missing_round_trips_and_is_clamped() {
    let old = EditRecipe::from_json(r#"{"process_version": 5, "exposure": 0.5}"#).unwrap();
    assert_eq!(old.calibration, crate::recipe::Calibration::default());
    let mut r = EditRecipe::default();
    r.calibration.green_saturation = 35.0;
    r.calibration.shadows_tint = -10.0;
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    r.calibration.blue_hue = -250.0;
    assert_eq!(r.clamped().calibration.blue_hue, -100.0);
}

#[test]
fn effects_default_when_missing_round_trip_and_are_clamped() {
    let old = EditRecipe::from_json(r#"{"process_version": 5, "exposure": 0.5}"#).unwrap();
    assert_eq!(old.effects, crate::recipe::Effects::default());
    let mut r = EditRecipe::default();
    r.effects.vignette_amount = -40.0;
    r.effects.grain_size = 60.0;
    assert_eq!(EditRecipe::from_json(&r.to_json()).unwrap(), r);
    r.effects.vignette_roundness = 140.0;
    assert_eq!(r.clamped().effects.vignette_roundness, 100.0);
}
