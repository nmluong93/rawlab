//! Lightroom Develop settings to rawlab: each Camera Raw key mapped to its recipe field and
//! setting group, slider by slider. Lightroom and rawlab sliders share ranges and defaults, so
//! most values carry over as they are.
//!
//! Only process version 2012 and later keys are read (`Exposure2012`, ...); the older
//! process's sliders (`Exposure`, `FillLight`, ...) have a different meaning and are reported
//! as not imported.

use std::collections::{BTreeSet, HashSet};

use super::crop::CROP_KEYS;
use super::settings::{LrSettings, LrValue};
use crate::recipe::{CurvePoint, EditRecipe, HSL_BANDS, Profile, SettingGroup, WhiteBalance};

type Set = fn(&mut EditRecipe, f32);

/// Keys whose value is one number, with the group they belong to and where they go.
const NUMBERS: &[(&str, SettingGroup, Set)] = {
    use SettingGroup::*;
    &[
        ("Exposure2012", Tone, |r, v| r.exposure = v),
        ("Contrast2012", Tone, |r, v| r.contrast = v),
        ("Highlights2012", Tone, |r, v| r.highlights = v),
        ("Shadows2012", Tone, |r, v| r.shadows = v),
        ("Whites2012", Tone, |r, v| r.whites = v),
        ("Blacks2012", Tone, |r, v| r.blacks = v),
        ("Texture", Presence, |r, v| r.texture = v),
        ("Clarity2012", Presence, |r, v| r.clarity = v),
        ("Dehaze", Presence, |r, v| r.dehaze = v),
        ("Vibrance", Presence, |r, v| r.vibrance = v),
        ("Saturation", Presence, |r, v| r.saturation = v),
        ("ParametricShadows", ToneCurve, |r, v| r.tone_curve.shadows = v),
        ("ParametricDarks", ToneCurve, |r, v| r.tone_curve.darks = v),
        ("ParametricLights", ToneCurve, |r, v| r.tone_curve.lights = v),
        ("ParametricHighlights", ToneCurve, |r, v| {
            r.tone_curve.highlights = v
        }),
        ("ParametricShadowSplit", ToneCurve, |r, v| {
            r.tone_curve.split_shadows = v
        }),
        ("ParametricMidtoneSplit", ToneCurve, |r, v| {
            r.tone_curve.split_midtones = v
        }),
        ("ParametricHighlightSplit", ToneCurve, |r, v| {
            r.tone_curve.split_highlights = v
        }),
        // Lightroom keeps the shadow and highlight wheels' hue and saturation under their
        // older Split Toning names.
        ("SplitToningShadowHue", ColorGrading, |r, v| {
            r.color_grading.shadows.hue = v
        }),
        ("SplitToningShadowSaturation", ColorGrading, |r, v| {
            r.color_grading.shadows.saturation = v
        }),
        ("SplitToningHighlightHue", ColorGrading, |r, v| {
            r.color_grading.highlights.hue = v
        }),
        ("SplitToningHighlightSaturation", ColorGrading, |r, v| {
            r.color_grading.highlights.saturation = v
        }),
        ("SplitToningBalance", ColorGrading, |r, v| {
            r.color_grading.balance = v
        }),
        ("ColorGradeShadowLum", ColorGrading, |r, v| {
            r.color_grading.shadows.luminance = v
        }),
        ("ColorGradeMidtoneHue", ColorGrading, |r, v| {
            r.color_grading.midtones.hue = v
        }),
        ("ColorGradeMidtoneSat", ColorGrading, |r, v| {
            r.color_grading.midtones.saturation = v
        }),
        ("ColorGradeMidtoneLum", ColorGrading, |r, v| {
            r.color_grading.midtones.luminance = v
        }),
        ("ColorGradeHighlightLum", ColorGrading, |r, v| {
            r.color_grading.highlights.luminance = v
        }),
        ("ColorGradeGlobalHue", ColorGrading, |r, v| {
            r.color_grading.global.hue = v
        }),
        ("ColorGradeGlobalSat", ColorGrading, |r, v| {
            r.color_grading.global.saturation = v
        }),
        ("ColorGradeGlobalLum", ColorGrading, |r, v| {
            r.color_grading.global.luminance = v
        }),
        ("ColorGradeBlending", ColorGrading, |r, v| {
            r.color_grading.blending = v
        }),
        ("ShadowTint", Calibration, |r, v| r.calibration.shadows_tint = v),
        ("RedHue", Calibration, |r, v| r.calibration.red_hue = v),
        ("RedSaturation", Calibration, |r, v| {
            r.calibration.red_saturation = v
        }),
        ("GreenHue", Calibration, |r, v| r.calibration.green_hue = v),
        ("GreenSaturation", Calibration, |r, v| {
            r.calibration.green_saturation = v
        }),
        ("BlueHue", Calibration, |r, v| r.calibration.blue_hue = v),
        ("BlueSaturation", Calibration, |r, v| {
            r.calibration.blue_saturation = v
        }),
        ("PostCropVignetteAmount", Effects, |r, v| {
            r.effects.vignette_amount = v
        }),
        ("PostCropVignetteMidpoint", Effects, |r, v| {
            r.effects.vignette_midpoint = v
        }),
        ("PostCropVignetteRoundness", Effects, |r, v| {
            r.effects.vignette_roundness = v
        }),
        ("PostCropVignetteFeather", Effects, |r, v| {
            r.effects.vignette_feather = v
        }),
        ("PostCropVignetteHighlightContrast", Effects, |r, v| {
            r.effects.vignette_highlights = v
        }),
        ("GrainAmount", Effects, |r, v| r.effects.grain_amount = v),
        ("GrainSize", Effects, |r, v| r.effects.grain_size = v),
        ("GrainFrequency", Effects, |r, v| r.effects.grain_roughness = v),
        ("Sharpness", Detail, |r, v| r.sharpening.amount = v),
        ("SharpenRadius", Detail, |r, v| r.sharpening.radius = v),
        ("SharpenDetail", Detail, |r, v| r.sharpening.detail = v),
        ("SharpenEdgeMasking", Detail, |r, v| r.sharpening.masking = v),
        ("LuminanceSmoothing", Detail, |r, v| {
            r.noise_reduction.luminance = v
        }),
        ("LuminanceNoiseReductionDetail", Detail, |r, v| {
            r.noise_reduction.luminance_detail = v
        }),
        ("LuminanceNoiseReductionContrast", Detail, |r, v| {
            r.noise_reduction.luminance_contrast = v
        }),
        ("ColorNoiseReduction", Detail, |r, v| r.noise_reduction.color = v),
        ("ColorNoiseReductionDetail", Detail, |r, v| {
            r.noise_reduction.color_detail = v
        }),
        ("ColorNoiseReductionSmoothness", Detail, |r, v| {
            r.noise_reduction.color_smoothness = v
        }),
        ("LensProfileEnable", LensCorrections, |r, v| {
            r.lens.profile = v != 0.0
        }),
        ("LensProfileDistortionScale", LensCorrections, |r, v| {
            r.lens.profile_distortion = v
        }),
        ("LensProfileVignettingScale", LensCorrections, |r, v| {
            r.lens.profile_vignetting = v
        }),
        ("AutoLateralCA", LensCorrections, |r, v| {
            r.lens.remove_ca = v != 0.0
        }),
        ("LensManualDistortionAmount", LensCorrections, |r, v| {
            r.lens.distortion = v
        }),
        ("VignetteAmount", LensCorrections, |r, v| r.lens.vignetting = v),
        ("VignetteMidpoint", LensCorrections, |r, v| {
            r.lens.vignette_midpoint = v
        }),
    ]
};

/// Color mixer key prefixes, each followed by a band name from [`HSL_BANDS`].
const HSL_PREFIXES: [&str; 3] = ["HueAdjustment", "SaturationAdjustment", "LuminanceAdjustment"];

/// Point curve keys: master, red, green, blue.
const CURVES: [&str; 4] = [
    "ToneCurvePV2012",
    "ToneCurvePV2012Red",
    "ToneCurvePV2012Green",
    "ToneCurvePV2012Blue",
];

/// Keys that describe the preset or file rather than set an adjustment.
const METADATA: &[&str] = &[
    "UprightVersion",
    "GrainSeed",
    "CompatibleVersion",
    "AutoWhiteVersion",
    "AlreadyApplied",
    "CameraModelRestriction",
    "CameraProfileDigest",
    "Cluster",
    "ContactInfo",
    "Copyright",
    "Description",
    "Group",
    "HasSettings",
    "LensProfileDigest",
    "LensProfileFilename",
    "LensProfileName",
    "LensProfileSetup",
    "Name",
    "PresetType",
    "ProcessVersion",
    "ShortName",
    "SortName",
    "SupportsAmount",
    "SupportsAmount2",
    "SupportsColor",
    "SupportsHighDynamicRange",
    "SupportsMonochrome",
    "SupportsNormalDynamicRange",
    "SupportsOutputReferred",
    "SupportsSceneReferred",
    "ToneCurveName",
    "ToneCurveName2012",
    "ToneCurveName2012Blue",
    "ToneCurveName2012Green",
    "ToneCurveName2012Red",
    "UUID",
    "Version",
];

/// Keys whose Lightroom default is not zero, with that default: at the default they change
/// nothing, so they are not reported as left out.
const NONZERO_DEFAULTS: &[(&str, f32)] = &[
    ("CurveRefineSaturation", 100.0),
    ("DefringeGreenHueHi", 60.0),
    ("DefringeGreenHueLo", 40.0),
    ("DefringePurpleHueHi", 70.0),
    ("DefringePurpleHueLo", 30.0),
    ("PerspectiveScale", 100.0),
    ("PostCropVignetteStyle", 1.0),
];

/// The result of mapping Lightroom settings onto a recipe.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mapped {
    /// The recipe with every mapped setting applied; others keep their value.
    pub recipe: EditRecipe,
    /// The groups the settings touch, in [`SettingGroup::ALL`] order.
    pub groups: Vec<SettingGroup>,
    /// Keys that change something in Lightroom but have no rawlab equivalent, sorted.
    pub unmapped: Vec<String>,
}

/// Apply the Lightroom settings `lr` onto `onto`, key by key: a setting the file does not
/// name keeps its value, so a preset that sets only Exposure leaves Contrast alone.
pub(crate) fn map_settings(lr: &LrSettings, onto: &EditRecipe) -> Mapped {
    let mut r = onto.clone();
    let mut groups = HashSet::new();
    // The crop needs the photo's orientation and shape, so it is read by `crop`, not here.
    let mut used: BTreeSet<String> = METADATA.iter().chain(&CROP_KEYS).map(|k| k.to_string()).collect();

    for &(key, group, set) in NUMBERS {
        if let Some(v) = lr.number(key) {
            set(&mut r, v);
            groups.insert(group);
            used.insert(key.to_string());
        }
    }
    for (band, name) in r.hsl.iter_mut().zip(HSL_BANDS) {
        let fields = [&mut band.hue, &mut band.saturation, &mut band.luminance];
        for (prefix, field) in HSL_PREFIXES.iter().zip(fields) {
            let key = format!("{prefix}{name}");
            if let Some(v) = lr.number(&key) {
                *field = v;
                groups.insert(SettingGroup::ColorMixer);
                used.insert(key);
            }
        }
    }
    let curves = [
        &mut r.tone_curve.point,
        &mut r.tone_curve.red,
        &mut r.tone_curve.green,
        &mut r.tone_curve.blue,
    ];
    for (key, curve) in CURVES.into_iter().zip(curves) {
        if let Some(LrValue::Points(p)) = lr.get(key)
            && p.len() >= 2
        {
            *curve = p.iter().map(|&[x, y]| CurvePoint { x, y }).collect();
            groups.insert(SettingGroup::ToneCurve);
            used.insert(key.to_string());
        }
    }
    if let Some(wb) = white_balance(lr) {
        r.white_balance = wb;
        groups.insert(SettingGroup::WhiteBalance);
        used.extend(["WhiteBalance", "Temperature", "Tint"].map(String::from));
    }
    if let Some(name) = lr.text("CameraProfile") {
        r.profile = match name {
            "Adobe Standard" => Profile::Standard,
            _ => Profile::Dcp {
                name: name.to_string(),
            },
        };
        groups.insert(SettingGroup::Profile);
        used.insert("CameraProfile".to_string());
    }

    // Lightroom shows split toning from before Color Grading with Blending at 100.
    let split_toning = lr.iter().any(|(k, _)| k.starts_with("SplitToning"));
    if split_toning && lr.get("ColorGradeBlending").is_none() {
        r.color_grading.blending = 100.0;
    }

    let at_default = |k: &str, v: &LrValue| {
        NONZERO_DEFAULTS
            .iter()
            .any(|&(key, d)| key == k && v.number() == Some(d))
    };
    let unmapped = lr
        .iter()
        .filter(|(k, v)| !used.contains(*k) && !v.is_zero() && !at_default(k, v))
        .map(|(k, _)| k.to_string())
        .collect();
    Mapped {
        recipe: r.clamped(),
        groups: SettingGroup::ALL
            .into_iter()
            .filter(|g| groups.contains(g))
            .collect(),
        unmapped,
    }
}

/// `As Shot`, or an explicit temperature and tint. Lightroom's named presets (Daylight, ...)
/// come with their temperature in the file and read as custom. `Auto` depends on each photo,
/// so its temperature (that of the photo the preset was made on) is not imported.
fn white_balance(lr: &LrSettings) -> Option<WhiteBalance> {
    match lr.text("WhiteBalance") {
        Some("As Shot") => return Some(WhiteBalance::AsShot),
        Some("Auto") => return None,
        _ => {}
    }
    let temperature = lr.number("Temperature")?;
    let tint = lr.number("Tint").unwrap_or(0.0);
    Some(WhiteBalance::Custom { temperature, tint })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(pairs: &[(&str, LrValue)]) -> LrSettings {
        let mut s = LrSettings::default();
        for (k, v) in pairs {
            s.insert(*k, v.clone());
        }
        s
    }

    fn n(v: f64) -> LrValue {
        LrValue::Number(v)
    }

    fn t(v: &str) -> LrValue {
        LrValue::Text(v.into())
    }

    #[test]
    fn every_basic_slider_carries_over_one_to_one() {
        let lr = settings(&[
            ("Exposure2012", t("+0.75")),
            ("Contrast2012", n(15.0)),
            ("Highlights2012", n(-60.0)),
            ("Shadows2012", n(40.0)),
            ("Whites2012", n(10.0)),
            ("Blacks2012", n(-12.0)),
            ("Texture", n(5.0)),
            ("Clarity2012", n(8.0)),
            ("Dehaze", n(3.0)),
            ("Vibrance", n(20.0)),
            ("Saturation", n(-5.0)),
        ]);
        let m = map_settings(&lr, &EditRecipe::default());
        let r = &m.recipe;
        assert_eq!(
            [
                r.exposure,
                r.contrast,
                r.highlights,
                r.shadows,
                r.whites,
                r.blacks
            ],
            [0.75, 15.0, -60.0, 40.0, 10.0, -12.0]
        );
        assert_eq!(
            [r.texture, r.clarity, r.dehaze, r.vibrance, r.saturation],
            [5.0, 8.0, 3.0, 20.0, -5.0]
        );
        assert_eq!(m.groups, [SettingGroup::Tone, SettingGroup::Presence]);
        assert!(m.unmapped.is_empty());
    }

    #[test]
    fn settings_the_file_does_not_name_are_left_alone() {
        let onto = EditRecipe {
            contrast: 33.0,
            exposure: -1.0,
            ..Default::default()
        };
        let m = map_settings(&settings(&[("Exposure2012", n(0.5))]), &onto);
        assert_eq!(m.recipe.exposure, 0.5);
        assert_eq!(m.recipe.contrast, 33.0, "Contrast was not in the preset");
    }

    #[test]
    fn panels_map_to_their_fields() {
        let curve = LrValue::Points(vec![[0.0, 10.0], [128.0, 140.0], [255.0, 255.0]]);
        let lr = settings(&[
            ("HueAdjustmentOrange", n(-8.0)),
            ("SaturationAdjustmentBlue", n(-30.0)),
            ("LuminanceAdjustmentMagenta", n(12.0)),
            ("ParametricShadows", n(-20.0)),
            ("ParametricHighlightSplit", n(80.0)),
            ("ToneCurvePV2012", curve.clone()),
            ("ToneCurvePV2012Red", curve),
            ("SplitToningShadowHue", n(220.0)),
            ("SplitToningShadowSaturation", n(15.0)),
            ("SplitToningHighlightHue", n(45.0)),
            ("SplitToningBalance", n(-20.0)),
            ("ColorGradeMidtoneLum", n(5.0)),
            ("ColorGradeBlending", n(70.0)),
            ("ColorGradeGlobalSat", n(4.0)),
            ("ShadowTint", n(6.0)),
            ("BlueSaturation", n(25.0)),
            ("PostCropVignetteAmount", n(-15.0)),
            ("GrainFrequency", n(60.0)),
            ("Sharpness", n(40.0)),
            ("SharpenRadius", n(1.2)),
            ("ColorNoiseReduction", n(25.0)),
            ("LensProfileEnable", n(1.0)),
            ("AutoLateralCA", t("1")),
            ("LensManualDistortionAmount", n(7.0)),
            ("VignetteMidpoint", n(40.0)),
        ]);
        let r = map_settings(&lr, &EditRecipe::default()).recipe;
        assert_eq!(r.hsl[1].hue, -8.0);
        assert_eq!(r.hsl[5].saturation, -30.0);
        assert_eq!(r.hsl[7].luminance, 12.0);
        assert_eq!(
            (r.tone_curve.shadows, r.tone_curve.split_highlights),
            (-20.0, 80.0)
        );
        assert_eq!(r.tone_curve.point[1], CurvePoint { x: 128.0, y: 140.0 });
        assert_eq!(r.tone_curve.red.len(), 3);
        assert_eq!(r.tone_curve.green.len(), 2, "untouched channel stays linear");
        let g = r.color_grading;
        assert_eq!(
            (g.shadows.hue, g.shadows.saturation, g.highlights.hue),
            (220.0, 15.0, 45.0)
        );
        assert_eq!(
            (g.balance, g.midtones.luminance, g.blending, g.global.saturation),
            (-20.0, 5.0, 70.0, 4.0)
        );
        assert_eq!(
            (r.calibration.shadows_tint, r.calibration.blue_saturation),
            (6.0, 25.0)
        );
        assert_eq!(
            (r.effects.vignette_amount, r.effects.grain_roughness),
            (-15.0, 60.0)
        );
        assert_eq!((r.sharpening.amount, r.sharpening.radius), (40.0, 1.2));
        assert_eq!(r.noise_reduction.color, 25.0);
        assert!(r.lens.profile && r.lens.remove_ca);
        assert_eq!((r.lens.distortion, r.lens.vignette_midpoint), (7.0, 40.0));
    }

    #[test]
    fn groups_follow_the_keys_present() {
        let lr = settings(&[
            ("HueAdjustmentRed", n(1.0)),
            ("Sharpness", n(25.0)),
            ("WhiteBalance", t("As Shot")),
        ]);
        assert_eq!(
            map_settings(&lr, &EditRecipe::default()).groups,
            [
                SettingGroup::WhiteBalance,
                SettingGroup::ColorMixer,
                SettingGroup::Detail
            ]
        );
    }

    #[test]
    fn white_balance_reads_as_shot_or_temperature_and_tint() {
        let as_shot = settings(&[("WhiteBalance", t("As Shot")), ("Temperature", n(5500.0))]);
        let custom = settings(&[
            ("WhiteBalance", t("Daylight")),
            ("Temperature", n(5500.0)),
            ("Tint", n(10.0)),
        ]);
        let auto = settings(&[("WhiteBalance", t("Auto")), ("Temperature", n(5100.0))]);
        let onto = EditRecipe::default();
        assert_eq!(
            map_settings(&as_shot, &onto).recipe.white_balance,
            WhiteBalance::AsShot
        );
        assert_eq!(
            map_settings(&custom, &onto).recipe.white_balance,
            WhiteBalance::Custom {
                temperature: 5500.0,
                tint: 10.0
            }
        );
        let m = map_settings(&auto, &onto);
        assert!(m.groups.is_empty());
        assert_eq!(m.unmapped, ["Temperature", "WhiteBalance"]);
    }

    #[test]
    fn camera_profile_names_map_to_profiles() {
        let std = settings(&[("CameraProfile", t("Adobe Standard"))]);
        let other = settings(&[("CameraProfile", t("Camera Neutral"))]);
        let onto = EditRecipe::default();
        assert_eq!(map_settings(&std, &onto).recipe.profile, Profile::Standard);
        assert_eq!(
            map_settings(&other, &onto).recipe.profile,
            Profile::Dcp {
                name: "Camera Neutral".into()
            }
        );
    }

    #[test]
    fn unmapped_lists_only_settings_that_change_something() {
        let lr = settings(&[
            ("Exposure", n(1.0)),
            ("FillLight", n(0.0)),
            ("ConvertToGrayscale", t("True")),
            ("Look", LrValue::Nested),
            ("Version", t("15.0")),
            ("ToneCurveName2012", t("Linear")),
            ("Exposure2012", n(0.0)),
        ]);
        let m = map_settings(&lr, &EditRecipe::default());
        assert_eq!(m.unmapped, ["ConvertToGrayscale", "Exposure", "Look"]);
        assert_eq!(m.groups, [SettingGroup::Tone]);
    }

    #[test]
    fn settings_at_their_lightroom_default_are_not_reported() {
        let lr = settings(&[
            ("PostCropVignetteStyle", n(1.0)),
            ("PerspectiveScale", n(100.0)),
            ("UprightVersion", n(151388160.0)),
        ]);
        assert!(map_settings(&lr, &EditRecipe::default()).unmapped.is_empty());
        let changed = settings(&[("PerspectiveScale", n(90.0))]);
        assert_eq!(
            map_settings(&changed, &EditRecipe::default()).unmapped,
            ["PerspectiveScale"]
        );
    }

    #[test]
    fn split_toning_from_before_color_grading_blends_fully() {
        let old = settings(&[
            ("SplitToningShadowHue", n(200.0)),
            ("SplitToningShadowSaturation", n(20.0)),
        ]);
        assert_eq!(
            map_settings(&old, &EditRecipe::default())
                .recipe
                .color_grading
                .blending,
            100.0
        );
        let new = settings(&[
            ("SplitToningShadowHue", n(200.0)),
            ("ColorGradeBlending", n(40.0)),
        ]);
        assert_eq!(
            map_settings(&new, &EditRecipe::default())
                .recipe
                .color_grading
                .blending,
            40.0
        );
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let lr = settings(&[("Exposure2012", n(9.0)), ("Contrast2012", n(-400.0))]);
        let r = map_settings(&lr, &EditRecipe::default()).recipe;
        assert_eq!((r.exposure, r.contrast), (5.0, -100.0));
    }
}
