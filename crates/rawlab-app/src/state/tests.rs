//! Unit tests for the editor state and UI logic.

use super::files::preview_size;
use super::slider::{CalibrationParam, CurveParam, EffectParam, LensParam};
use super::*;
use rawlab_core::export::{FileSettings, Resize};
use rawlab_core::history::MAX_HISTORY;
use rawlab_core::recipe::{ProcessVersion, limits};
use rawlab_core::{CurvePoint, EditRecipe, ToneCurve, WhiteBalance};

fn state() -> EditorState {
    EditorState::new(5200.0, 4.0)
}

#[test]
fn as_shot_values_show_until_changed() {
    let s = state();
    assert!(s.is_as_shot());
    assert_eq!(s.value(Slider::Temperature), 5200.0);
    assert_eq!(s.value(Slider::Tint), 4.0);
}

#[test]
fn no_white_balance_estimate_keeps_a_custom_white_balance() {
    let mut s = state();
    s.set(Slider::Temperature, 4100.0, true);
    let before = s.recipe().white_balance;
    assert!(!s.apply_auto(
        s.revision(),
        AutoTarget::WhiteBalance,
        AutoResult::WhiteBalance(None)
    ));
    let target = AutoTarget::Slider(Slider::Tint);
    assert!(!s.apply_auto(s.revision(), target, AutoResult::WhiteBalance(None)));
    assert_eq!(s.recipe().white_balance, before);
}

#[test]
fn moving_temperature_keeps_as_shot_tint() {
    let mut s = state();
    s.set(Slider::Temperature, 3000.0, true);
    assert_eq!(
        s.recipe().white_balance,
        WhiteBalance::Custom {
            temperature: 3000.0,
            tint: 4.0
        }
    );
    s.set_as_shot();
    assert!(s.is_as_shot());
}

#[test]
fn every_slider_sets_and_resets() {
    for sl in Slider::every() {
        let mut s = state();
        let (lo, hi) = sl.range();
        let target = lo + (hi - lo) * 0.75;
        s.set(sl, target, true);
        assert_eq!(s.value(sl), target, "{sl:?}");
        s.reset(sl);
        assert_eq!(s.value(sl), state().value(sl), "{sl:?}");
    }
}

#[test]
fn values_are_clamped() {
    let mut s = state();
    s.set(Slider::Exposure, 12.0, true);
    assert_eq!(s.value(Slider::Exposure), 5.0);
    s.set(Slider::Shadows, -400.0, true);
    assert_eq!(s.value(Slider::Shadows), -100.0);
}

#[test]
fn one_drag_is_one_undo_step() {
    let mut s = state();
    s.set(Slider::Exposure, 0.1, true);
    s.set(Slider::Exposure, 0.5, false);
    s.set(Slider::Exposure, 1.0, false);
    s.undo();
    assert_eq!(s.value(Slider::Exposure), 0.0);
    s.redo();
    assert_eq!(s.value(Slider::Exposure), 1.0);
}

#[test]
fn new_edit_clears_redo() {
    let mut s = state();
    s.set(Slider::Contrast, 10.0, true);
    s.undo();
    assert!(s.can_redo());
    s.set(Slider::Shadows, 5.0, true);
    assert!(!s.can_redo());
}

#[test]
fn reset_all_is_undoable() {
    let mut s = state();
    s.set(Slider::Whites, 30.0, true);
    s.reset_all();
    assert_eq!(s.recipe(), &EditRecipe::default());
    s.undo();
    assert_eq!(s.value(Slider::Whites), 30.0);
}

#[test]
fn slider_widget_snaps_are_not_edits() {
    // An as-shot white balance off the slider grid, rounded by the widget when drawn.
    assert!(Slider::Temperature.is_snap_of(5237.0, 5250.0));
    assert!(Slider::Tint.is_snap_of(4.37, 4.0));
    assert!(Slider::Exposure.is_snap_of(0.437, 0.45));
    // Clamped into range.
    assert!(Slider::Temperature.is_snap_of(1500.0, 2000.0));
    // One step or more is a real move.
    assert!(!Slider::Temperature.is_snap_of(5237.0, 5300.0));
    assert!(!Slider::Tint.is_snap_of(4.0, 5.0));
    assert!(!Slider::Exposure.is_snap_of(0.45, 0.5));
}

#[test]
fn picking_a_profile_is_one_undoable_step() {
    let mut s = state();
    s.set_profile(rawlab_core::Profile::CameraMatrix);
    assert_eq!(s.recipe().profile, rawlab_core::Profile::CameraMatrix);
    assert_eq!(
        s.history().steps().last().map(|st| st.label.as_str()),
        Some("Profile: Camera Matrix")
    );
    let steps = s.history().steps().len();
    // Picking the profile already in use records nothing.
    s.set_profile(rawlab_core::Profile::CameraMatrix);
    assert_eq!(s.history().steps().len(), steps);
    s.undo();
    assert_eq!(s.recipe().profile, rawlab_core::Profile::Standard);
}

#[test]
fn old_process_version_updates_in_one_undoable_step() {
    let old = EditRecipe {
        process_version: 1,
        blacks: -40.0,
        ..Default::default()
    };
    let mut s = state().with_recipe_for_test(old.clone());
    assert!(s.has_old_process());
    s.update_process_version();
    assert!(!s.has_old_process());
    // Every setting is kept; only the math changes.
    assert_eq!(
        s.recipe().process_version,
        rawlab_core::recipe::CURRENT_PROCESS_VERSION
    );
    assert_eq!(s.value(Slider::Blacks), -40.0);
    assert_eq!(
        s.history().steps().last().map(|st| st.label.as_str()),
        Some("Update Process Version")
    );
    s.undo();
    assert_eq!(s.recipe(), &old);
    // A current recipe has nothing to update.
    assert!(!state().has_old_process());
    assert_eq!(state().process_update_note(), "");
}

#[test]
fn the_update_note_says_what_an_old_version_lacks() {
    let with = |v: u32| {
        state().with_recipe_for_test(EditRecipe {
            process_version: v,
            ..Default::default()
        })
    };
    assert_eq!(
        with(1).process_update_note(),
        "This photo uses process version 1: weaker Blacks and Whites, no highlight recovery, softer demosaic, \
         global Highlights and Shadows, single-scale noise reduction."
    );
    assert_eq!(
        with(2).process_update_note(),
        "This photo uses process version 2: no highlight recovery, softer demosaic, global Highlights and \
         Shadows, single-scale noise reduction."
    );
    assert_eq!(
        with(3).process_update_note(),
        "This photo uses process version 3: softer demosaic with more color fringes at 1:1, global Highlights \
         and Shadows, single-scale noise reduction."
    );
    assert_eq!(
        with(4).process_update_note(),
        "This photo uses process version 4: global Highlights and Shadows, which flatten bright midtones and \
         textures, single-scale noise reduction."
    );
    assert_eq!(
        with(5).process_update_note(),
        "This photo uses process version 5: single-scale noise reduction, which leaves color blotches at high \
         ISO."
    );
}

#[test]
fn unchanged_value_does_not_bump_revision() {
    let mut s = state();
    s.set(Slider::Blacks, 0.0, true);
    assert_eq!(s.revision(), 0);
    assert!(!s.can_undo());
    s.set(Slider::Blacks, -10.0, true);
    assert_eq!(s.revision(), 1);
}

#[test]
fn undo_history_is_bounded() {
    let mut s = state();
    for i in 0..(MAX_HISTORY + 50) {
        s.set(Slider::Exposure, (i % 2) as f32, true);
    }
    let mut steps = 0;
    while s.can_undo() {
        s.undo();
        steps += 1;
    }
    // The first kept step is the oldest one left, so one fewer undo than steps.
    assert_eq!(steps, MAX_HISTORY - 1);
}

#[test]
fn preview_fits_view_and_never_upscales() {
    assert_eq!(preview_size((800.0, 600.0), 2.0, (6000, 4000)), (1600, 1067));
    assert_eq!(preview_size((800.0, 600.0), 1.0, (400, 300)), (400, 300));
    assert_eq!(preview_size((100.0, 400.0), 1.0, (4000, 6000)), (100, 150));
}

#[test]
fn open_dialog_offers_decodable_formats_in_both_cases() {
    let exts = open_dialog_extensions();
    for e in ["arw", "ARW", "sr2", "cr3", "CR3", "nef", "dng", "DNG"] {
        assert!(exts.iter().any(|x| x == e), "{e}");
    }
    assert_eq!(
        exts.len(),
        2 * rawlab_core::decode::default_decoder().extensions().len()
    );
}

#[test]
fn slider_lists_cover_every_control_once() {
    let all = Slider::every();
    assert_eq!(all.len(), 8 + 5 + 4 + 3 + 24 + 12 + 2 + 7 + 5 + 3 + 2 + 3 + 4 + 6);
    for (i, a) in all.iter().enumerate() {
        assert!(!all[i + 1..].contains(a), "{a:?} listed twice");
    }
}

#[test]
fn presence_and_mixer_sliders_map_to_the_recipe() {
    let mut s = state();
    s.set(Slider::Texture, 12.0, true);
    s.set(Slider::Clarity, -35.0, true);
    s.set(Slider::Dehaze, 60.0, true);
    s.set(Slider::Vibrance, 40.0, true);
    s.set(Slider::Saturation, -20.0, true);
    s.set(Slider::Hsl(1, HslChannel::Hue), 15.0, true);
    s.set(Slider::Hsl(5, HslChannel::Luminance), -30.0, true);
    s.set(Slider::Curve(CurveParam::Lights), 25.0, true);
    s.set(Slider::Curve(CurveParam::SplitMidtones), 60.0, true);
    let r = s.recipe();
    assert_eq!((r.vibrance, r.saturation), (40.0, -20.0));
    assert_eq!((r.texture, r.clarity, r.dehaze), (12.0, -35.0, 60.0));
    assert_eq!(r.hsl[1].hue, 15.0);
    assert_eq!(r.hsl[5].luminance, -30.0);
    assert_eq!(r.hsl[5].hue, 0.0);
    assert_eq!(r.tone_curve.lights, 25.0);
    assert_eq!(r.tone_curve.split_midtones, 60.0);
    assert_eq!(Slider::Hsl(4, HslChannel::Saturation).label(), "Aqua");
}

#[test]
fn split_sliders_reset_to_their_defaults() {
    let mut s = state();
    let sl = Slider::Curve(CurveParam::SplitHighlights);
    s.set(sl, 80.0, true);
    s.reset(sl);
    assert_eq!(s.value(sl), 75.0);
    assert_eq!(sl.range(), limits::SPLIT);
}

#[test]
fn reset_color_mixer_clears_every_range() {
    let mut s = state();
    s.set(Slider::Hsl(0, HslChannel::Hue), 50.0, true);
    s.set(Slider::Hsl(7, HslChannel::Saturation), -50.0, true);
    s.reset_hsl();
    assert_eq!(s.recipe().hsl, EditRecipe::default().hsl);
    s.undo();
    assert_eq!(s.value(Slider::Hsl(7, HslChannel::Saturation)), -50.0);
}

#[test]
fn color_grading_sliders_edit_their_wheel_and_reset() {
    let mut s = state();
    s.set(Slider::Grade(GradeRange::Highlights, HslChannel::Hue), 45.0, true);
    s.set(
        Slider::Grade(GradeRange::Highlights, HslChannel::Saturation),
        30.0,
        true,
    );
    s.set(
        Slider::Grade(GradeRange::Global, HslChannel::Luminance),
        -10.0,
        true,
    );
    s.set(Slider::GradeBalance, 20.0, true);
    let g = s.recipe().color_grading;
    assert_eq!((g.highlights.hue, g.highlights.saturation), (45.0, 30.0));
    assert_eq!(g.global.luminance, -10.0);
    assert_eq!(g.shadows, rawlab_core::recipe::GradeWheel::default());
    assert_eq!(g.balance, 20.0);
    assert_eq!(
        Slider::Grade(GradeRange::Highlights, HslChannel::Hue).range(),
        (0.0, 360.0)
    );
    assert_eq!(
        Slider::Grade(GradeRange::Midtones, HslChannel::Hue).history_label(),
        "Midtones Hue"
    );
    // Blending resets to its default of 50, not 0.
    s.set(Slider::GradeBlending, 90.0, true);
    s.reset(Slider::GradeBlending);
    assert_eq!(s.value(Slider::GradeBlending), 50.0);
    s.reset_color_grading();
    assert!(s.recipe().color_grading.is_neutral());
    s.undo();
    assert_eq!(s.recipe().color_grading.highlights.hue, 45.0);
}

#[test]
fn calibration_sliders_edit_the_panel_and_reset() {
    let mut s = state();
    s.set(Slider::Calibration(CalibrationParam::ShadowsTint), -12.0, true);
    s.set(Slider::Calibration(CalibrationParam::GreenHue), 30.0, true);
    s.set(Slider::Calibration(CalibrationParam::BlueSaturation), -40.0, true);
    let c = s.recipe().calibration;
    assert_eq!(
        (c.shadows_tint, c.green_hue, c.blue_saturation),
        (-12.0, 30.0, -40.0)
    );
    assert_eq!(c.red_hue, 0.0);
    assert_eq!(
        Slider::Calibration(CalibrationParam::GreenHue).history_label(),
        "Calibration Green Primary Hue"
    );
    s.reset_calibration();
    assert_eq!(
        s.recipe().calibration,
        rawlab_core::recipe::Calibration::default()
    );
    s.undo();
    assert_eq!(s.recipe().calibration.green_hue, 30.0);
}

#[test]
fn effects_sliders_edit_the_panel_and_reset_to_their_defaults() {
    let mut s = state();
    let midpoint = Slider::Effect(EffectParam::VignetteMidpoint);
    assert_eq!(s.value(midpoint), 50.0);
    s.set(Slider::Effect(EffectParam::VignetteAmount), -35.0, true);
    s.set(midpoint, 20.0, true);
    s.set(Slider::Effect(EffectParam::GrainSize), 70.0, true);
    let e = s.recipe().effects;
    assert_eq!(
        (e.vignette_amount, e.vignette_midpoint, e.grain_size),
        (-35.0, 20.0, 70.0)
    );
    assert_eq!(Slider::Effect(EffectParam::VignetteAmount).range(), limits::TONE);
    assert_eq!(Slider::Effect(EffectParam::GrainSize).range(), limits::PERCENT);
    assert_eq!(
        Slider::Effect(EffectParam::GrainSize).history_label(),
        "Grain Size"
    );
    s.reset(midpoint);
    assert_eq!(s.value(midpoint), 50.0, "resets to Lightroom's default");
    s.reset_effects();
    assert_eq!(s.recipe().effects, rawlab_core::recipe::Effects::default());
    s.undo();
    assert_eq!(s.recipe().effects.grain_size, 70.0);
}

fn pts(v: &[(f32, f32)]) -> Vec<CurvePoint> {
    v.iter().map(|&(x, y)| CurvePoint { x, y }).collect()
}

#[test]
fn curve_points_add_in_order_and_select_existing() {
    let line = pts(&[(0.0, 0.0), (255.0, 255.0)]);
    let (v, i) = add_curve_point(&line, 128.0, 150.0);
    assert_eq!(i, 1);
    assert_eq!(v, pts(&[(0.0, 0.0), (128.0, 150.0), (255.0, 255.0)]));
    let (v2, i2) = add_curve_point(&v, 129.0, 20.0);
    assert_eq!((v2, i2), (v.clone(), 1));
    let (v3, _) = add_curve_point(&v, 400.0, -9.0);
    assert_eq!(v3.len(), 3, "x=255 is taken by the end point");
}

#[test]
fn curve_points_move_within_neighbours_and_ends_stay_put() {
    let v = pts(&[(0.0, 0.0), (100.0, 100.0), (200.0, 200.0), (255.0, 255.0)]);
    let m = move_curve_point(&v, 1, 250.0, 300.0);
    assert_eq!(m[1], CurvePoint { x: 198.0, y: 255.0 });
    let m = move_curve_point(&v, 0, 50.0, 30.0);
    assert_eq!(m[0], CurvePoint { x: 0.0, y: 30.0 });
    assert_eq!(move_curve_point(&v, 9, 1.0, 1.0), v);
}

#[test]
fn curve_end_points_cannot_be_removed() {
    let v = pts(&[(0.0, 0.0), (100.0, 120.0), (255.0, 255.0)]);
    assert_eq!(remove_curve_point(&v, 1).len(), 2);
    assert_eq!(remove_curve_point(&v, 0), v);
    assert_eq!(remove_curve_point(&v, 2), v);
}

#[test]
fn nearest_curve_point_respects_radius() {
    let v = pts(&[(0.0, 0.0), (100.0, 120.0), (255.0, 255.0)]);
    assert_eq!(nearest_curve_point(&v, 104.0, 118.0, 8.0), Some(1));
    assert_eq!(nearest_curve_point(&v, 150.0, 150.0, 8.0), None);
}

#[test]
fn curve_edits_are_undoable_and_reset_to_a_line() {
    let mut s = state();
    let (v, i) = add_curve_point(s.curve_points(CurveChannel::Red), 128.0, 160.0);
    s.set_curve_points(CurveChannel::Red, v.clone(), true);
    s.set_curve_points(CurveChannel::Red, move_curve_point(&v, i, 128.0, 170.0), false);
    assert_eq!(s.curve_points(CurveChannel::Red)[1].y, 170.0);
    assert_eq!(s.curve_points(CurveChannel::Rgb).len(), 2);
    s.undo();
    assert_eq!(
        s.curve_points(CurveChannel::Red).len(),
        2,
        "one drag is one undo step"
    );
    s.redo();
    s.reset_curve(CurveChannel::Red);
    assert_eq!(s.recipe().tone_curve, ToneCurve::default());
}

#[test]
fn curve_display_shows_the_selected_channel() {
    let c = ToneCurve {
        blue: pts(&[(0.0, 0.0), (128.0, 180.0), (255.0, 255.0)]),
        lights: 50.0,
        ..Default::default()
    };
    let blue = curve_display(&c, CurveChannel::Blue);
    let red = curve_display(&c, CurveChannel::Red);
    let rgb = curve_display(&c, CurveChannel::Rgb);
    assert_eq!(blue.len(), 256);
    assert!(blue[128] > 170.0);
    assert!((red[128] - 128.0).abs() < 0.5, "red view ignores other curves");
    assert!(rgb[160] > 162.0, "RGB view includes the parametric sliders");
}

#[test]
fn only_local_sliders_need_guides() {
    let local = |v| -> Vec<_> {
        Slider::every()
            .into_iter()
            .filter(|s| s.needs_guides(v))
            .collect()
    };
    assert_eq!(
        local(ProcessVersion::V4),
        vec![Slider::Texture, Slider::Clarity, Slider::Dehaze]
    );
    assert_eq!(
        local(ProcessVersion::V5),
        vec![
            Slider::Highlights,
            Slider::Shadows,
            Slider::Texture,
            Slider::Clarity,
            Slider::Dehaze
        ]
    );
}

#[test]
fn resize_menu_keeps_values_until_the_choice_changes() {
    let r = Resize::LongEdge(3000);
    assert_eq!(set_resize(r, Some(ResizeKind::LongEdge)), r);
    assert_eq!(
        set_resize(r, Some(ResizeKind::Percentage)),
        Resize::Percentage(50.0)
    );
    assert_eq!(set_resize(r, None), Resize::None);
    assert_eq!(
        set_resize(Resize::None, Some(ResizeKind::ShortEdge)),
        Resize::ShortEdge(1365)
    );
    for k in ResizeKind::ALL {
        assert_eq!(ResizeKind::of(k.default_resize()), Some(k));
    }
}

#[test]
fn export_summary_shows_size_quality_and_limit() {
    let mut s = FileSettings {
        quality: 80,
        resize: Resize::LongEdge(2048),
        ..Default::default()
    };
    assert_eq!(export_summary(&s, (6000, 4000)), "2048 x 1365 px, quality 80");
    s.limit_kb = Some(500);
    assert_eq!(
        export_summary(&s, (6000, 4000)),
        "2048 x 1365 px, quality 80, at most 500 KB"
    );
    s.resize = Resize::Percentage(400.0);
    s.dont_enlarge = false;
    s.limit_kb = None;
    assert_eq!(
        export_summary(&s, (20000, 10000)),
        "80000 x 40000 px, quality 80 (image is too large for JPEG (80000x40000, max 65535))"
    );
}

#[test]
fn export_window_closes_only_when_the_export_starts() {
    assert!(!dialog_stays_open(true, true), "started: close");
    assert!(
        dialog_stays_open(true, false),
        "save dialog cancelled or size error: stay"
    );
    assert!(!dialog_stays_open(false, false), "already closed stays closed");
}

#[test]
fn second_export_waits_for_the_first() {
    assert!(can_start_export(true, false));
    assert!(!can_start_export(true, true), "a running export blocks another");
    assert!(
        !can_start_export(false, false),
        "nothing to export without a photo"
    );
}

/// Replays the editor's calls for one drag and counts the undo steps it made.
fn undo_steps_for_drag(start_on_point: bool) -> usize {
    let ch = CurveChannel::Rgb;
    let mut st = EditorState::new(5500.0, 0.0);
    let (v, i) = add_curve_point(st.curve_points(ch), 100.0, 100.0);
    let added = !start_on_point;
    if start_on_point {
        // The point already exists before the gesture: no history yet.
        let mut r = st.recipe().clone();
        r.tone_curve.point = v;
        st = st.with_recipe_for_test(r);
    } else {
        st.set_curve_points(ch, v, true);
    }
    for (n, y) in [110.0, 120.0, 130.0].into_iter().enumerate() {
        let v = move_curve_point(st.curve_points(ch), i, 100.0, y);
        st.set_curve_points(ch, v, drag_move_begins_edit(n == 0, added));
    }
    let mut steps = 0;
    while st.can_undo() {
        st.undo();
        steps += 1;
    }
    steps
}

#[test]
fn one_curve_drag_is_one_undo_step() {
    assert_eq!(undo_steps_for_drag(false), 1, "drag that adds a point");
    assert_eq!(undo_steps_for_drag(true), 1, "drag on an existing point");
}

fn kit_lens() -> rawlab_core::ProfileLens {
    rawlab_core::ProfileLens {
        maker: "Sony".into(),
        model: "FE 28-70mm f/3.5-5.6 OSS".into(),
    }
}

#[test]
fn lens_toggles_and_profile_choice_are_undoable() {
    let mut s = state();
    s.set_remove_ca(true);
    assert!(s.recipe().lens.remove_ca);
    s.set_profile_lens(Some(kit_lens()));
    assert!(
        s.recipe().lens.profile,
        "picking a lens turns profile corrections on"
    );
    assert_eq!(s.recipe().lens.profile_lens, Some(kit_lens()));
    s.set_lens_profile(false);
    assert!(!s.recipe().lens.profile);
    s.undo();
    assert!(s.recipe().lens.profile);
    s.undo();
    assert_eq!(s.recipe().lens.profile_lens, None);
    s.set(Slider::Lens(LensParam::Distortion), 40.0, true);
    s.reset_lens();
    assert_eq!(s.recipe().lens, rawlab_core::LensCorrection::default());
}

#[test]
fn lens_sliders_reset_to_their_own_defaults() {
    let mut s = state();
    for (sl, default) in [
        (Slider::Lens(LensParam::ProfileDistortion), 100.0),
        (Slider::Lens(LensParam::ProfileVignetting), 100.0),
        (Slider::Lens(LensParam::Midpoint), 50.0),
        (Slider::Lens(LensParam::Vignetting), 0.0),
    ] {
        s.set(sl, 10.0, true);
        s.reset(sl);
        assert_eq!(s.value(sl), default, "{sl:?}");
    }
    assert_eq!(
        Slider::Lens(LensParam::ProfileDistortion).range(),
        limits::LENS_AMOUNT
    );
}

#[test]
fn lens_summary_explains_the_profile_in_use() {
    use rawlab_core::{LensCorrection, PhotoLens};
    // A manual lens: the decoder drops the "----" placeholder, so nothing names the lens.
    let manual = PhotoLens::default();
    let none = lens_summary(&manual, &LensCorrection::default());
    assert!(!none.available);
    assert!(
        none.text.contains("recorded no lens") && none.text.contains("Pick the lens"),
        "{}",
        none.text
    );
    // A named lens lensfun does not know.
    let odd = PhotoLens {
        lens_model: Some("Mystery 35mm".into()),
        ..Default::default()
    };
    let s = lens_summary(&odd, &LensCorrection::default());
    assert!(s.text.contains("\"Mystery 35mm\""), "{}", s.text);
    assert_eq!(picker_maker(&manual, &LensCorrection::default()), None);

    let chosen = LensCorrection {
        profile_lens: Some(kit_lens()),
        ..Default::default()
    };
    let s = lens_summary(&manual, &chosen);
    assert!(
        s.available && s.text.contains("FE 28-70mm") && s.text.contains("by hand"),
        "{}",
        s.text
    );
    assert!(s.attribution.is_some_and(|a| a.contains("lensfun")));
    assert_eq!(picker_maker(&manual, &chosen).as_deref(), Some("Sony"));

    // The camera's own data needs no credit line.
    let sony = PhotoLens {
        embedded: rawlab_core::LensProfile::from_sony(&[2, 0, -100], None, None),
        lens_model: Some("FE 50mm F1.8".into()),
        ..Default::default()
    };
    let s = lens_summary(&sony, &LensCorrection::default());
    assert!(
        s.available && s.attribution.is_none() && s.text.contains("FE 50mm F1.8"),
        "{}",
        s.text
    );
}

#[test]
fn launch_args_take_a_file_and_the_smoke_test_flag() {
    use std::ffi::OsString;
    let args = |v: &[&str]| LaunchArgs::parse(v.iter().map(OsString::from)).unwrap();
    assert_eq!(args(&[]), LaunchArgs::default());
    let a = args(&["--smoke-test", "a.ARW"]);
    assert!(a.smoke_test);
    assert_eq!(a.file.as_deref(), Some(std::path::Path::new("a.ARW")));
    assert!(!args(&["a.ARW"]).smoke_test);
}

#[test]
fn launch_args_refuse_an_unknown_flag() {
    let err = LaunchArgs::parse(["--smoke_test"].map(std::ffi::OsString::from)).unwrap_err();
    assert!(err.contains("--smoke_test"), "{err}");
}

#[test]
fn smoke_test_closes_after_enough_frames() {
    assert!(!smoke_test_done(0));
    assert!(!smoke_test_done(launch::SMOKE_TEST_FRAMES - 1));
    assert!(smoke_test_done(launch::SMOKE_TEST_FRAMES));
}

fn auto_values() -> rawlab_core::AutoSettings {
    rawlab_core::AutoSettings {
        exposure: 1.25,
        contrast: 12.0,
        highlights: -40.0,
        shadows: 30.0,
        whites: 15.0,
        blacks: -10.0,
        vibrance: 20.0,
        saturation: 5.0,
    }
}

#[test]
fn auto_button_sets_its_sliders_in_one_undo_step() {
    let mut s = state();
    s.set(Slider::Texture, 25.0, true);
    let rev = s.revision();
    assert!(s.apply_auto(rev, AutoTarget::Tone, AutoResult::Tone(auto_values())));
    assert_eq!(s.value(Slider::Exposure), 1.25);
    assert_eq!(s.value(Slider::Highlights), -40.0);
    assert_eq!(s.value(Slider::Saturation), 5.0);
    assert_eq!(s.value(Slider::Texture), 25.0, "Auto leaves other sliders alone");
    s.undo();
    for sl in Slider::AUTO {
        assert_eq!(s.value(sl), 0.0, "{sl:?}");
    }
    assert_eq!(s.value(Slider::Texture), 25.0);
}

#[test]
fn auto_steps_are_named_in_history() {
    let mut s = state();
    assert!(s.apply_auto(s.revision(), AutoTarget::Tone, AutoResult::Tone(auto_values())));
    assert_eq!(s.history().steps().last().unwrap().label, "Auto Tone");
    let target = AutoTarget::Slider(Slider::Shadows);
    assert!(s.apply_auto(
        s.revision(),
        target,
        AutoResult::Tone(rawlab_core::AutoSettings {
            shadows: 45.0,
            ..auto_values()
        })
    ));
    assert_eq!(s.history().steps().last().unwrap().label, "Auto Shadows");
    assert_eq!(AutoTarget::WhiteBalance.history_label(), "Auto White Balance");
}

#[test]
fn auto_values_cover_exactly_the_auto_sliders() {
    let mut r = EditRecipe::default();
    auto_values().write(&mut r);
    let s = state().with_recipe_for_test(r);
    let base = state();
    for sl in Slider::every() {
        let changed = s.value(sl) != base.value(sl);
        assert_eq!(changed, Slider::AUTO.contains(&sl), "{sl:?}");
    }
}

#[test]
fn stale_auto_results_are_dropped() {
    let mut s = state();
    let rev = s.revision();
    s.set(Slider::Exposure, -1.0, true);
    assert!(!s.apply_auto(rev, AutoTarget::Tone, AutoResult::Tone(auto_values())));
    assert_eq!(s.value(Slider::Exposure), -1.0);
}

#[test]
fn shift_double_click_sets_only_that_slider() {
    let mut s = state();
    s.set(Slider::Exposure, -0.5, true);
    let target = AutoTarget::for_slider(Slider::Shadows).expect("Shadows has an Auto value");
    assert!(s.apply_auto(s.revision(), target, AutoResult::Tone(auto_values())));
    assert_eq!(s.value(Slider::Shadows), 30.0);
    assert_eq!(s.value(Slider::Exposure), -0.5);
    s.undo();
    assert_eq!(s.value(Slider::Shadows), 0.0);
    assert_eq!(AutoTarget::for_slider(Slider::Texture), None);
    assert_eq!(
        AutoTarget::on_double_click(Slider::Shadows, true),
        Some(AutoTarget::Slider(Slider::Shadows))
    );
    assert_eq!(
        AutoTarget::on_double_click(Slider::Shadows, false),
        None,
        "plain double-click resets"
    );
    assert_eq!(
        AutoTarget::on_double_click(Slider::Texture, true),
        None,
        "no Auto value: reset"
    );
    assert_eq!(AutoTarget::for_slider(Slider::Curve(CurveParam::Lights)), None);
}

#[test]
fn auto_white_balance_and_per_slider_white_balance() {
    let auto_wb = WhiteBalance::Custom {
        temperature: 3400.0,
        tint: 12.0,
    };
    let mut s = state();
    assert!(s.apply_auto(
        s.revision(),
        AutoTarget::WhiteBalance,
        AutoResult::WhiteBalance(Some(auto_wb))
    ));
    assert_eq!(s.recipe().white_balance, auto_wb);

    // Shift+double-click on Temp takes only the temperature, keeping the as-shot tint.
    let mut s = state();
    let target = AutoTarget::for_slider(Slider::Temperature).expect("Temp has an Auto value");
    assert!(s.apply_auto(s.revision(), target, AutoResult::WhiteBalance(Some(auto_wb))));
    assert_eq!(s.value(Slider::Temperature), 3400.0);
    assert_eq!(s.value(Slider::Tint), 4.0);
}

#[test]
fn run_auto_answers_with_the_kind_of_value_asked_for() {
    let frame = rawlab_core::synthetic::gradient_frame(64, 48);
    let proxy = rawlab_core::AnalysisProxy::from_frame(&frame);
    let r = EditRecipe::default();
    assert!(matches!(
        run_auto(AutoTarget::Tone, &proxy, &frame, &r),
        AutoResult::Tone(_)
    ));
    assert!(matches!(
        run_auto(AutoTarget::WhiteBalance, &proxy, &frame, &r),
        AutoResult::WhiteBalance(_)
    ));
    assert!(matches!(
        run_auto(AutoTarget::Slider(Slider::Tint), &proxy, &frame, &r),
        AutoResult::WhiteBalance(_)
    ));
    assert!(matches!(
        run_auto(AutoTarget::Slider(Slider::Whites), &proxy, &frame, &r),
        AutoResult::Tone(_)
    ));
}

// Library, autosave and thumbnail cache.

mod library {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use rawlab_core::catalog::ImportReport;
    use rawlab_core::{CatalogPhoto, EditRecipe, PhotoId};

    use super::super::*;

    fn photo(id: i64, name: &str) -> CatalogPhoto {
        CatalogPhoto {
            id: PhotoId(id),
            path: PathBuf::from(format!("/photos/{name}")),
            file_name: name.into(),
            camera: None,
            lens: None,
            captured: None,
            edited: false,
            has_thumbnail: true,
            rating: 0,
            flag: rawlab_core::Flag::Unflagged,
            label: rawlab_core::ColorLabel::None,
            keywords: Vec::new(),
            collections: Vec::new(),
            copy: None,
        }
    }

    fn library() -> LibraryState {
        let mut l = LibraryState::default();
        l.set_photos(
            vec![photo(1, "a.arw"), photo(2, "b.arw"), photo(3, "c.arw")],
            |p| p != Path::new("/photos/b.arw"),
        );
        l
    }

    #[test]
    fn missing_originals_are_flagged_once() {
        let l = library();
        assert!(!l.is_missing(PhotoId(1)));
        assert!(l.is_missing(PhotoId(2)));
    }

    #[test]
    fn selection_survives_a_refresh_only_while_listed() {
        let mut l = library();
        l.select(Some(PhotoId(3)));
        assert_eq!(l.selected(), Some(PhotoId(3)));
        l.set_photos(vec![photo(1, "a.arw"), photo(3, "c.arw")], |_| true);
        assert_eq!(l.selected(), Some(PhotoId(3)));
        l.set_photos(vec![photo(1, "a.arw")], |_| true);
        assert_eq!(l.selected(), None);
        // An id that is not listed cannot be selected.
        l.select(Some(PhotoId(42)));
        assert_eq!(l.selected(), None);
    }

    #[test]
    fn photo_removed_while_opening_is_not_shown() {
        let mut l = library();
        assert!(l.can_show(Some(PhotoId(2))));
        assert!(l.can_show(None));
        l.set_photos(vec![photo(1, "a.arw")], |_| true);
        assert!(!l.can_show(Some(PhotoId(2))));
    }

    #[test]
    fn neighbor_steps_and_stops_at_the_ends() {
        let l = library();
        assert_eq!(l.neighbor(None, 1), Some(PhotoId(1)));
        assert_eq!(l.neighbor(Some(PhotoId(1)), 1), Some(PhotoId(2)));
        assert_eq!(l.neighbor(Some(PhotoId(1)), -1), Some(PhotoId(1)));
        assert_eq!(l.neighbor(Some(PhotoId(2)), 5), Some(PhotoId(3)));
        assert_eq!(LibraryState::default().neighbor(None, 1), None);
    }

    #[test]
    fn badges_update_without_reloading() {
        let mut l = library();
        l.set_edited(PhotoId(1), true);
        assert!(l.photo(PhotoId(1)).unwrap().edited);
        let mut p = photo(4, "d.arw");
        p.has_thumbnail = false;
        l.set_photos(vec![p], |_| true);
        l.set_has_thumbnail(PhotoId(4));
        assert!(l.photo(PhotoId(4)).unwrap().has_thumbnail);
    }

    #[test]
    fn grid_columns_fit_the_width() {
        assert_eq!(grid_columns(1000.0, 176.0), 5);
        assert_eq!(grid_columns(100.0, 176.0), 1);
        assert_eq!(grid_columns(f32::NAN, 176.0), 1);
        assert_eq!(grid_columns(1000.0, 0.0), 1);
    }

    #[test]
    fn autosave_waits_for_the_drag_to_stop() {
        let t0 = Instant::now();
        let mut a = Autosave::new(0, t0);
        assert_eq!(a.due_in(t0), None);
        a.observe(1, t0);
        a.observe(2, t0 + Duration::from_millis(300));
        // 300 ms after the last change: 200 ms to go.
        assert_eq!(
            a.due_in(t0 + Duration::from_millis(600)),
            Some(Duration::from_millis(200))
        );
        assert_eq!(a.due_in(t0 + Duration::from_millis(900)), Some(Duration::ZERO));
        a.mark_saved(a.revision());
        assert!(!a.dirty());
        assert_eq!(a.due_in(t0 + Duration::from_secs(5)), None);
        // Undo back to the saved revision is not a change.
        a.observe(2, t0 + Duration::from_secs(6));
        assert!(!a.dirty());
    }

    #[test]
    fn failed_save_stays_dirty_and_retries_later() {
        let t0 = Instant::now();
        let mut a = Autosave::new(0, t0);
        a.observe(1, t0);
        let t1 = t0 + Duration::from_secs(1);
        assert_eq!(a.due_in(t1), Some(Duration::ZERO));
        assert!(a.mark_failed(t1));
        assert!(a.dirty());
        assert_eq!(a.due_in(t1), Some(AUTOSAVE_RETRY));
        assert_eq!(a.due_in(t1 + AUTOSAVE_RETRY), Some(Duration::ZERO));
        // A second failure in a row is not reported again.
        assert!(!a.mark_failed(t1 + AUTOSAVE_RETRY));
        a.mark_saved(1);
        assert!(!a.dirty());
        // The next failure after a success is reported.
        a.observe(2, t1);
        assert!(a.mark_failed(t1));
    }

    #[test]
    fn reopened_photo_starts_from_saved_edits_without_undo() {
        let saved = EditRecipe {
            exposure: 9.0, // out of range: clamped
            contrast: 20.0,
            ..Default::default()
        };
        let s = EditorState::from_saved(5000.0, 0.0, &saved, None);
        assert_eq!(s.recipe().exposure, 5.0);
        assert_eq!(s.recipe().contrast, 20.0);
        assert!(!s.can_undo());
        assert_eq!(s.revision(), 0);
    }

    #[test]
    fn reopened_photo_resumes_its_stored_history() {
        let mut first = EditorState::new(5000.0, 0.0);
        first.set(Slider::Exposure, 1.0, true);
        first.set(Slider::Contrast, 15.0, true);
        let stored = first.history().clone();
        let s = EditorState::from_saved(5000.0, 0.0, first.recipe(), Some(stored));
        assert!(s.can_undo());
        assert_eq!(s.history().steps().len(), 3);
        // Edits made elsewhere since (a Sync) start a new history at the saved recipe.
        let synced = EditRecipe {
            vibrance: 20.0,
            ..first.recipe().clone()
        };
        let s = EditorState::from_saved(5000.0, 0.0, &synced, Some(first.history().clone()));
        assert!(!s.can_undo());
    }

    #[test]
    fn import_status_counts_and_names_failures() {
        let mut r = ImportReport {
            photos: vec![PhotoId(1), PhotoId(2), PhotoId(3)],
            added: 2,
            failed: vec![],
        };
        assert_eq!(import_status(&r), "Imported 2 photos · 1 already in the catalog");
        r.failed.push((PathBuf::from("/x/bad.arw"), "broken".into()));
        r.photos.truncate(1);
        r.added = 1;
        assert_eq!(
            import_status(&r),
            "Imported 1 photo · could not import bad.arw: broken"
        );
        r.failed.push((PathBuf::from("/x/worse.arw"), "gone".into()));
        assert!(import_status(&r).ends_with("2 could not be imported (first: bad.arw: broken)"));
    }

    fn ids(loads: &[ThumbLoad]) -> Vec<PhotoId> {
        loads.iter().map(|l| l.id).collect()
    }

    #[test]
    fn thumb_cache_loads_each_once_and_drops_the_least_recent() {
        let mut c: ThumbCache<u32> = ThumbCache::new(2);
        let all = [PhotoId(1), PhotoId(2), PhotoId(3)];
        let first = c.start_loading(&all[..2]);
        assert_eq!(ids(&first), all[..2]);
        assert!(c.start_loading(&all[..2]).is_empty());
        c.finish(first[0], Some(10));
        c.finish(first[1], Some(20));
        assert_eq!(c.get(PhotoId(1)), Some(&10)); // 1 is now more recent than 2
        let third = c.start_loading(&all);
        assert_eq!(ids(&third), [PhotoId(3)]);
        c.finish(third[0], Some(30));
        assert_eq!(c.loaded(), 2);
        assert_eq!(c.get(PhotoId(2)), None);
        assert_eq!(c.get(PhotoId(1)), Some(&10));
        // Dropped thumbnails load again when scrolled back into view.
        assert_eq!(ids(&c.start_loading(&[PhotoId(2)])), [PhotoId(2)]);
    }

    #[test]
    fn thumb_cache_ignores_stale_results_and_remembers_failures() {
        let mut c: ThumbCache<u32> = ThumbCache::new(10);
        let loads = c.start_loading(&[PhotoId(1), PhotoId(2)]);
        c.invalidate(PhotoId(1));
        c.finish(loads[0], Some(1)); // arrived after the photo changed: dropped
        assert_eq!(c.get(PhotoId(1)), None);
        assert!(!c.failed(PhotoId(2)), "still loading");
        c.finish(loads[1], None);
        assert!(c.start_loading(&[PhotoId(2)]).is_empty());
        assert_eq!(c.get(PhotoId(2)), None);
        assert!(c.failed(PhotoId(2)));
        assert!(!c.failed(PhotoId(1)));
    }

    #[test]
    fn thumb_cache_keeps_the_reload_when_the_old_load_arrives_late() {
        let mut c: ThumbCache<u32> = ThumbCache::new(10);
        let old = c.start_loading(&[PhotoId(1)])[0];
        // The photo was edited: its thumbnail is invalidated and requested again before the
        // first load came back.
        c.invalidate(PhotoId(1));
        let new = c.start_loading(&[PhotoId(1)])[0];
        c.finish(old, Some(1));
        assert_eq!(c.get(PhotoId(1)), None);
        c.finish(new, Some(2));
        assert_eq!(c.get(PhotoId(1)), Some(&2));
    }
}

#[test]
fn crop_drag_is_one_undo_step_and_clamped() {
    let mut st = state();
    let c1 = rawlab_core::Crop {
        left: 0.1,
        ..Default::default()
    };
    let c2 = rawlab_core::Crop {
        left: 0.2,
        ..Default::default()
    };
    st.set_crop(c1, true);
    st.set_crop(c2, false);
    assert_eq!(st.recipe().crop, c2);
    st.undo();
    assert!(st.recipe().crop.is_identity());
    st.set_crop(
        rawlab_core::Crop {
            angle: 90.0,
            ..Default::default()
        },
        true,
    );
    assert_eq!(st.recipe().crop.angle, 45.0);
}

#[test]
fn detail_sliders_map_to_the_recipe_and_reset() {
    use super::slider::DetailParam;
    let mut st = state();
    st.set(Slider::Detail(DetailParam::Amount), 70.0, true);
    st.set(Slider::Detail(DetailParam::Radius), 9.0, true);
    st.set(Slider::Detail(DetailParam::ColorSmoothness), 10.0, true);
    let r = st.recipe();
    assert_eq!(r.sharpening.amount, 70.0);
    assert_eq!(r.sharpening.radius, 3.0, "clamped to the range");
    assert_eq!(r.noise_reduction.color_smoothness, 10.0);
    st.reset(Slider::Detail(DetailParam::Radius));
    assert_eq!(st.recipe().sharpening.radius, 1.0);
    st.reset_detail();
    assert_eq!(st.recipe().sharpening, rawlab_core::Sharpening::default());
    assert_eq!(
        st.recipe().noise_reduction,
        rawlab_core::NoiseReduction::default()
    );
    assert_eq!(Slider::Detail(DetailParam::Radius).decimals(), 1);
}

#[test]
fn nudges_step_and_clamp() {
    let mut st = state();
    st.nudge(Slider::Exposure, 1.0);
    assert!((st.value(Slider::Exposure) - 0.05).abs() < 1e-6);
    st.nudge(Slider::Contrast, -10.0);
    assert_eq!(st.value(Slider::Contrast), -10.0);
    st.nudge(Slider::Contrast, -1000.0);
    assert_eq!(st.value(Slider::Contrast), -100.0);
    // Each nudge is its own undo step.
    st.undo();
    assert_eq!(st.value(Slider::Contrast), -10.0);
}

#[test]
fn panel_reset_is_one_undo_step_and_touches_only_its_group() {
    let mut st = state();
    st.set(Slider::Temperature, 6500.0, true);
    st.set(Slider::Exposure, 1.0, true);
    st.set(Slider::Clarity, 20.0, true);
    st.reset_group(&Slider::BASIC);
    assert!(st.is_as_shot());
    assert_eq!(st.value(Slider::Exposure), 0.0);
    assert_eq!(st.value(Slider::Clarity), 20.0);
    st.undo();
    assert_eq!(st.value(Slider::Exposure), 1.0);
    assert!(!st.is_as_shot());
}

// Multiple selection in the Library (Sync, batch export, ratings).

mod selection {
    use std::path::PathBuf;

    use rawlab_core::{CatalogPhoto, PhotoId};

    use super::super::*;

    fn library(n: i64) -> LibraryState {
        let photos = (1..=n)
            .map(|id| CatalogPhoto {
                id: PhotoId(id),
                path: PathBuf::from(format!("/p/{id}.arw")),
                file_name: format!("{id}.arw"),
                camera: None,
                lens: None,
                captured: None,
                edited: false,
                has_thumbnail: false,
                rating: 0,
                flag: rawlab_core::Flag::Unflagged,
                label: rawlab_core::ColorLabel::None,
                keywords: Vec::new(),
                collections: Vec::new(),
                copy: None,
            })
            .collect();
        let mut l = LibraryState::default();
        l.set_photos(photos, |_| true);
        l
    }

    #[test]
    fn plain_select_replaces_the_selection() {
        let mut l = library(4);
        l.select(Some(PhotoId(1)));
        l.toggle(PhotoId(3));
        l.select(Some(PhotoId(2)));
        assert_eq!(l.selection(), &[PhotoId(2)]);
        l.select(None);
        assert!(l.selection().is_empty());
    }

    #[test]
    fn cmd_click_adds_and_removes() {
        let mut l = library(4);
        l.select(Some(PhotoId(1)));
        l.toggle(PhotoId(3));
        assert_eq!(l.selection(), &[PhotoId(1), PhotoId(3)]);
        assert_eq!(l.selected(), Some(PhotoId(3)));
        l.toggle(PhotoId(3));
        assert_eq!(l.selection(), &[PhotoId(1)]);
        assert_eq!(l.selected(), Some(PhotoId(1)));
        l.toggle(PhotoId(99));
        assert_eq!(l.selection(), &[PhotoId(1)]);
    }

    #[test]
    fn shift_click_selects_a_range_either_way() {
        let mut l = library(5);
        l.select(Some(PhotoId(4)));
        l.extend_to(PhotoId(2));
        assert_eq!(l.selection(), &[PhotoId(2), PhotoId(3), PhotoId(4)]);
        assert_eq!(l.selected(), Some(PhotoId(2)));
        let mut l = library(5);
        l.extend_to(PhotoId(2));
        assert_eq!(l.selection(), &[PhotoId(2)], "nothing active: just that photo");
    }

    #[test]
    fn select_all_and_refresh_drop_removed_photos() {
        let mut l = library(3);
        l.select_all();
        assert_eq!(l.selection().len(), 3);
        assert_eq!(l.selected(), Some(PhotoId(1)));
        let keep: Vec<_> = l
            .photos()
            .iter()
            .filter(|p| p.id != PhotoId(2))
            .cloned()
            .collect();
        l.set_photos(keep, |_| true);
        assert_eq!(l.selection(), &[PhotoId(1), PhotoId(3)]);
        assert!(l.is_selected(PhotoId(3)) && !l.is_selected(PhotoId(2)));
    }

    #[test]
    fn marks_go_to_the_selection_or_the_active_photo() {
        let mut l = library(3);
        assert!(l.mark_targets().is_empty());
        l.select(Some(PhotoId(2)));
        assert_eq!(l.mark_targets(), vec![PhotoId(2)]);
        l.toggle(PhotoId(3));
        l.set_mark(&l.mark_targets(), Mark::Rating(4));
        let ratings: Vec<u8> = l.photos().iter().map(|p| p.rating).collect();
        assert_eq!(ratings, vec![0, 4, 4]);
    }

    #[test]
    fn filter_hides_photos_and_keeps_the_total() {
        let mut l = library(4);
        l.set_mark(&[PhotoId(2), PhotoId(4)], Mark::Flag(rawlab_core::Flag::Pick));
        l.set_filter(LibraryFilter {
            flag: FlagFilter::Picked,
            ..LibraryFilter::default()
        });
        let shown: Vec<PhotoId> = l.photos().iter().map(|p| p.id).collect();
        assert_eq!(shown, vec![PhotoId(2), PhotoId(4)]);
        assert_eq!(l.total(), 4);
        assert!(
            l.photo(PhotoId(1)).is_some(),
            "hidden photos are still in the catalog"
        );
        assert_eq!(l.neighbor(Some(PhotoId(2)), 1), Some(PhotoId(4)));
        l.toggle(PhotoId(1));
        assert!(!l.is_selected(PhotoId(1)), "a hidden photo cannot be added");
    }

    #[test]
    fn rejecting_under_a_filter_moves_to_the_next_photo() {
        let mut l = library(3);
        l.set_filter(LibraryFilter {
            flag: FlagFilter::NotRejected,
            ..LibraryFilter::default()
        });
        l.select(Some(PhotoId(2)));
        l.set_mark(&[PhotoId(2)], Mark::Flag(rawlab_core::Flag::Reject));
        assert_eq!(l.photos().len(), 2);
        assert_eq!(l.selected(), Some(PhotoId(3)));
        assert_eq!(l.selection(), &[PhotoId(3)]);
        l.select(Some(PhotoId(3)));
        l.set_mark(&[PhotoId(3)], Mark::Flag(rawlab_core::Flag::Reject));
        assert_eq!(l.selected(), Some(PhotoId(1)), "the last photo moves back");
    }

    #[test]
    fn edited_only_filter_follows_autosave() {
        let mut l = library(2);
        l.set_filter(LibraryFilter {
            edited_only: true,
            ..LibraryFilter::default()
        });
        assert!(l.photos().is_empty());
        l.set_edited(PhotoId(2), true);
        assert_eq!(l.photos().len(), 1);
        l.set_has_thumbnail(PhotoId(2));
        assert!(l.photos()[0].has_thumbnail);
    }

    #[test]
    fn keyword_edits_update_counts_and_the_keyword_filter() {
        let mut l = library(3);
        l.edit_keywords(&[PhotoId(1), PhotoId(2)], &KeywordEdit::Add(vec!["Beach".into()]));
        l.set_filter(LibraryFilter {
            keyword: Some("beach".into()),
            ..LibraryFilter::default()
        });
        assert_eq!(l.keywords(), &[("Beach".to_string(), 2)]);
        let shown: Vec<PhotoId> = l.photos().iter().map(|p| p.id).collect();
        assert_eq!(shown, vec![PhotoId(1), PhotoId(2)]);

        l.edit_keywords(&[PhotoId(3)], &KeywordEdit::Add(vec!["BEACH".into()]));
        assert_eq!(l.keywords(), &[("Beach".to_string(), 3)], "the known spelling");
        assert_eq!(l.photos().len(), 3);

        l.edit_keywords(&[PhotoId(1), PhotoId(2)], &KeywordEdit::Remove("beach".into()));
        assert_eq!(l.photos().len(), 1);
        l.edit_keywords(&[PhotoId(3)], &KeywordEdit::Remove("Beach".into()));
        assert!(l.keywords().is_empty(), "the last use drops it");
        assert!(l.photos().is_empty(), "hidden under the keyword filter");
    }

    #[test]
    fn a_collection_shows_its_photos_and_follows_changes() {
        use rawlab_core::catalog::{Collection, CollectionId};
        let id = CollectionId(7);
        let alps = Collection::manual(id, "Alps");
        let mut l = library(4);
        l.set_source(Some(id));
        assert_eq!(l.source(), None, "an unknown collection shows every photo");
        l.set_collections(vec![alps.clone()]);
        l.set_in_collection(id, &[PhotoId(2), PhotoId(4)], true);
        assert_eq!(l.collections(), &[(alps.clone(), 2)]);
        l.set_source(Some(id));
        let shown: Vec<PhotoId> = l.photos().iter().map(|p| p.id).collect();
        assert_eq!(shown, vec![PhotoId(2), PhotoId(4)]);
        assert_eq!(l.total(), 4);

        // The filter applies within the collection.
        l.set_mark(&[PhotoId(4)], Mark::Rating(3));
        l.set_filter(LibraryFilter {
            min_rating: 1,
            ..LibraryFilter::default()
        });
        assert_eq!(l.photos().len(), 1);
        l.set_filter(LibraryFilter::default());

        l.select(Some(PhotoId(2)));
        l.set_in_collection(id, &[PhotoId(2)], false);
        assert_eq!(l.collections(), &[(alps.clone(), 1)]);
        assert_eq!(
            l.selected(),
            Some(PhotoId(4)),
            "the photo taken out leaves the grid"
        );

        l.forget_collection(id);
        l.set_collections(Vec::new());
        assert_eq!(l.source(), None, "a deleted collection shows every photo");
        assert_eq!(l.photos().len(), 4);
        assert!(l.photos().iter().all(|p| p.collections.is_empty()));
    }

    #[test]
    fn a_smart_collection_follows_marks_as_they_change() {
        use rawlab_core::catalog::{Collection, CollectionId, CollectionKind, Rule, SmartRules};
        let id = CollectionId(9);
        let picks = Collection {
            kind: CollectionKind::Smart(SmartRules {
                rules: vec![Rule::Flag {
                    flag: rawlab_core::Flag::Pick,
                }],
                ..SmartRules::default()
            }),
            ..Collection::manual(id, "Picks")
        };
        let mut l = library(3);
        l.set_collections(vec![picks]);
        l.set_source(Some(id));
        assert!(l.photos().is_empty());
        l.set_mark(&[PhotoId(1), PhotoId(3)], Mark::Flag(rawlab_core::Flag::Pick));
        let shown: Vec<PhotoId> = l.photos().iter().map(|p| p.id).collect();
        assert_eq!(shown, vec![PhotoId(1), PhotoId(3)]);
        assert_eq!(l.collection_count(id), 2);
        l.set_mark(&[PhotoId(1)], Mark::Flag(rawlab_core::Flag::Reject));
        assert_eq!(l.photos().len(), 1);
        assert_eq!(l.collection_count(id), 1);
    }

    #[test]
    fn smart_collections_follow_saved_edits_and_keywords() {
        use rawlab_core::catalog::{Collection, CollectionId, CollectionKind, Rule, SmartRules, TextMatch};
        let smart = |id, rule| Collection {
            kind: CollectionKind::Smart(SmartRules {
                rules: vec![rule],
                ..SmartRules::default()
            }),
            ..Collection::manual(CollectionId(id), "Smart")
        };
        let mut l = library(3);
        l.set_collections(vec![
            smart(1, Rule::Edited { edited: true }),
            smart(
                2,
                Rule::Keyword {
                    text: TextMatch::Is,
                    value: "beach".into(),
                },
            ),
        ]);
        l.set_source(Some(CollectionId(1)));
        l.set_edited(PhotoId(2), true);
        let shown: Vec<PhotoId> = l.photos().iter().map(|p| p.id).collect();
        assert_eq!(shown, vec![PhotoId(2)]);
        l.set_edited_many(&[(PhotoId(1), true), (PhotoId(2), false)]);
        assert_eq!(l.photos()[0].id, PhotoId(1));
        assert_eq!(l.collection_count(CollectionId(1)), 1);

        l.set_source(Some(CollectionId(2)));
        l.edit_keywords(&[PhotoId(3)], &KeywordEdit::Add(vec!["Beach".into()]));
        assert_eq!(l.photos()[0].id, PhotoId(3));
        assert_eq!(l.collection_count(CollectionId(2)), 1);
    }

    #[test]
    fn the_grid_follows_its_sort_order_and_marks_move_photos() {
        let mut l = library(3);
        l.select(Some(PhotoId(2)));
        l.set_sort(LibrarySort {
            keys: vec![SortKey::new(SortField::Rating, true)],
        });
        l.set_mark(&[PhotoId(3)], Mark::Rating(5));
        let order = |l: &LibraryState| l.photos().iter().map(|p| p.id.0).collect::<Vec<_>>();
        assert_eq!(order(&l), [3, 1, 2], "the five-star photo moves to the front");
        assert_eq!(l.selected(), Some(PhotoId(2)), "the selection stays");
        assert_eq!(
            l.neighbor(Some(PhotoId(3)), 1),
            Some(PhotoId(1)),
            "keys walk the new order"
        );
        l.set_sort(LibrarySort::default());
        assert_eq!(order(&l), [1, 2, 3]);
        // A refresh from the catalog keeps the order.
        l.set_sort(LibrarySort {
            keys: vec![SortKey::new(SortField::FileName, true)],
        });
        let again: Vec<_> = l.photos().to_vec();
        l.set_photos(again, |_| true);
        assert_eq!(order(&l), [3, 2, 1]);
    }

    #[test]
    fn an_unchanged_save_leaves_the_grid_alone() {
        let mut l = library(3);
        l.set_filter(LibraryFilter {
            edited_only: true,
            ..LibraryFilter::default()
        });
        l.set_edited(PhotoId(2), true);
        l.select(Some(PhotoId(2)));
        // Hidden behind a filter change, a refilter would move the selection; none happens.
        l.set_edited(PhotoId(2), true);
        assert_eq!(l.selected(), Some(PhotoId(2)));
        assert_eq!(l.photos().len(), 1);
        // Without the Edited filter or an edits rule, only the badge changes.
        l.set_filter(LibraryFilter::default());
        l.set_edited(PhotoId(1), true);
        assert!(l.photos()[0].edited);
        assert_eq!(l.photos().len(), 3);
    }
}

#[test]
fn history_steps_are_named_and_a_drag_is_one_step() {
    let mut s = state();
    s.set(Slider::Exposure, 0.2, true);
    s.set(Slider::Exposure, 0.4, false);
    s.set(Slider::Exposure, 0.6, false);
    s.set(Slider::Shadows, 25.0, true);
    let labels: Vec<&str> = s.history().steps().iter().map(|st| st.label.as_str()).collect();
    assert_eq!(labels, ["Opened", "Exposure +0.60", "Shadows +25"]);
}

#[test]
fn jumping_to_a_history_step_renders_it_and_new_edits_branch_from_there() {
    let mut s = state();
    s.set(Slider::Exposure, 1.0, true);
    s.set(Slider::Contrast, 20.0, true);
    let rev = s.revision();
    s.jump(1);
    assert_eq!(s.revision(), rev + 1);
    assert_eq!(s.recipe().contrast, 0.0);
    assert!(s.can_redo());
    s.jump(1);
    assert_eq!(
        s.revision(),
        rev + 1,
        "jumping to the current step changes nothing"
    );
    s.set(Slider::Clarity, 10.0, true);
    assert!(!s.can_redo());
    assert_eq!(s.history().steps().len(), 3);
}

#[test]
fn whole_recipe_changes_carry_their_own_label() {
    let mut s = state();
    let next = EditRecipe {
        clarity: 30.0,
        ..s.recipe().clone()
    };
    s.apply_recipe(next.clone(), "Preset: Punchy");
    s.apply_recipe(next, "Preset: Punchy");
    assert_eq!(s.history().steps().len(), 2, "an unchanged recipe adds no step");
    assert_eq!(s.history().steps()[1].label, "Preset: Punchy");
}

#[test]
fn white_balance_picks_are_one_named_step() {
    let mut s = state();
    let daylight = rawlab_core::develop::WbPreset::Daylight.white_balance();
    s.set_white_balance(daylight, &wb_step_label("Daylight"));
    assert_eq!(s.recipe().white_balance, daylight);
    assert_eq!(s.value(Slider::Temperature), 5500.0);
    assert_eq!(s.history().steps()[1].label, "White Balance: Daylight");
    s.undo();
    assert!(s.is_as_shot());
}

#[test]
fn mask_edits_go_through_history() {
    let mut s = state();
    let m = new_mask(linear_from_drag([0.5, 0.0], [0.5, 0.5]), &[]);
    s.set_masks(vec![m], true);
    s.set_mask_amount(0, MaskParam::Exposure, 9.0, true);
    assert_eq!(s.recipe().masks[0].amounts.exposure, 4.0, "clamped to the slider");
    s.set_mask_amount(5, MaskParam::Exposure, 1.0, true);
    assert_eq!(s.history().steps().len(), 3, "a missing mask changes nothing");
    s.undo();
    s.undo();
    assert!(s.recipe().masks.is_empty());
}

#[test]
fn mask_refine_is_clamped_and_undoable() {
    let mut s = state();
    let m = new_mask(linear_from_drag([0.5, 0.0], [0.5, 0.5]), &[]);
    s.set_masks(vec![m], true);
    let refine = rawlab_core::recipe::MaskRefine {
        amount: 150.0,
        range: rawlab_core::recipe::MaskRange::COLOR,
    };
    s.set_mask_refine(0, refine, true);
    assert_eq!(s.recipe().masks[0].refine.amount, 100.0, "clamped");
    assert_eq!(
        s.recipe().masks[0].refine.range,
        rawlab_core::recipe::MaskRange::COLOR
    );
    s.set_mask_refine(3, refine, true);
    assert_eq!(s.history().steps().len(), 3, "a missing mask changes nothing");
    s.undo();
    assert_eq!(s.recipe().masks[0].refine, Default::default());
}

mod libraries {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use rawlab_core::catalog::LockOwner;

    use super::super::gate::ago;
    use super::super::settings::RECENT_LIBRARIES;
    use super::super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn settings_survive_a_round_trip_and_bad_files_start_fresh() {
        let mut s = Settings::default();
        s.remember(&p("/Volumes/SSD/rawlab Library"), Some("abc".into()));
        s.library_sort = LibrarySort {
            keys: vec![SortKey::new(SortField::Rating, true)],
        };
        assert_eq!(Settings::from_json(&s.to_json()), s);
        assert_eq!(Settings::from_json("not json"), Settings::default());
        // Settings written by a build with fewer fields still load.
        assert_eq!(Settings::from_json("{}"), Settings::default());
        // A sort field from a newer build resets only the sort.
        let newer = s.to_json().replace("\"rating\"", "\"faces\"");
        let read = Settings::from_json(&newer);
        assert_eq!(read.library_sort, LibrarySort::default());
        assert_eq!(read.recent, s.recent);
    }

    #[test]
    fn hidden_panels_are_kept_and_an_unreadable_layout_resets_alone() {
        use crate::state::PanelLayout;
        let mut s = Settings::default();
        s.remember(&p("/lib"), None);
        s.panels.toggle_sides();
        assert_eq!(Settings::from_json(&s.to_json()).panels, s.panels);
        let json = s.to_json();
        let broken = json.replace("\"left\": false", "\"left\": \"maybe\"");
        assert_ne!(broken, json);
        let read = Settings::from_json(&broken);
        assert_eq!(read.panels, PanelLayout::default());
        assert_eq!(read.recent, s.recent);
    }

    #[test]
    fn the_backup_schedule_is_kept_and_an_unknown_one_resets_alone() {
        use rawlab_core::catalog::BackupSchedule;
        let mut s = Settings::default();
        assert_eq!(s.backup, BackupSchedule::Weekly);
        s.backup = BackupSchedule::Daily;
        s.remember(&p("/lib"), None);
        assert_eq!(Settings::from_json(&s.to_json()).backup, BackupSchedule::Daily);
        let newer = s.to_json().replace("\"daily\"", "\"hourly\"");
        let read = Settings::from_json(&newer);
        assert_eq!(read.backup, BackupSchedule::Weekly);
        assert_eq!(read.recent, s.recent);
    }

    #[test]
    fn recent_libraries_are_newest_first_without_repeats() {
        let mut s = Settings::default();
        for i in 0..RECENT_LIBRARIES + 2 {
            s.remember(&p(&format!("/lib{i}")), None);
        }
        s.remember(&p("/lib3"), Some("id3".into()));
        assert_eq!(s.recent.len(), RECENT_LIBRARIES);
        assert_eq!(s.recent[0], p("/lib3"));
        assert_eq!(s.recent.iter().filter(|r| **r == p("/lib3")).count(), 1);
        assert_eq!(s.last_library, Some(p("/lib3")));
        assert_eq!(s.last_library_id.as_deref(), Some("id3"));
        s.forget_last();
        assert_eq!((s.last_library, s.last_library_id), (None, None));
        assert_eq!(s.recent.len(), RECENT_LIBRARIES);
    }

    #[test]
    fn settings_live_in_each_systems_settings_folder_never_in_the_app() {
        let home = Path::new("/Users/me");
        let none = |_: &str| None::<OsString>;
        assert_eq!(
            settings_file(home, "macos", none),
            p("/Users/me/Library/Application Support/rawlab/settings.json")
        );
        assert_eq!(
            settings_file(Path::new("/home/me"), "linux", none),
            p("/home/me/.config/rawlab/settings.json")
        );
        let xdg = |k: &str| (k == "XDG_CONFIG_HOME").then(|| OsString::from("/cfg"));
        assert_eq!(settings_file(home, "linux", xdg), p("/cfg/rawlab/settings.json"));
        let relative = |_: &str| Some(OsString::from("cfg"));
        assert_eq!(
            settings_file(Path::new("/home/me"), "linux", relative),
            p("/home/me/.config/rawlab/settings.json")
        );
        let appdata = |k: &str| (k == "APPDATA").then(|| OsString::from("C:/Users/me/AppData/Roaming"));
        assert_eq!(
            settings_file(Path::new("C:/Users/me"), "windows", appdata),
            p("C:/Users/me/AppData/Roaming/rawlab/settings.json")
        );
    }

    #[test]
    fn launch_opens_the_last_library_or_says_it_is_missing() {
        let legacy = p("/Users/me/Pictures/rawlab");
        let mut s = Settings::default();
        s.remember(&p("/Volumes/SSD/rawlab Library"), Some("id".into()));
        assert_eq!(
            startup(&s, &legacy, |_| true),
            Startup::Open(p("/Volumes/SSD/rawlab Library"))
        );
        assert_eq!(
            startup(&s, &legacy, |_| false),
            Startup::Missing {
                folder: p("/Volumes/SSD/rawlab Library"),
                id: Some("id".into())
            }
        );
    }

    #[test]
    fn first_launch_keeps_an_old_catalog_or_asks() {
        let legacy = legacy_library_folder(Path::new("/Users/me"));
        assert_eq!(legacy, p("/Users/me/Pictures/rawlab"));
        let fresh = Settings::default();
        assert_eq!(
            startup(&fresh, &legacy, |f| f == legacy),
            Startup::Open(legacy.clone())
        );
        assert_eq!(startup(&fresh, &legacy, |_| false), Startup::Choose);
        // After closing a library on purpose, launch asks again instead of reopening the old one.
        let mut closed = Settings::default();
        closed.remember(&p("/Volumes/SSD/rawlab Library"), None);
        closed.forget_last();
        assert_eq!(startup(&closed, &legacy, |_| true), Startup::Choose);
        assert_eq!(
            suggested_library_parent(Path::new("/Users/me")),
            p("/Users/me/Pictures")
        );
    }

    fn owner(host: &str) -> LockOwner {
        LockOwner {
            host: host.into(),
            pid: 7,
            since: 1_000,
            heartbeat: 1_000 + 3_600,
        }
    }

    #[test]
    fn library_screens_explain_what_happened() {
        let folder = p("/Volumes/SSD/rawlab Library");
        let now = 1_000 + 3_600 + 30;
        let (title, text) = gate_text(&Gate::Missing(folder.clone()), "Air", now);
        assert_eq!(title, "Library not found");
        assert!(text.contains("/Volumes/SSD/rawlab Library") && text.contains("plug the drive in"));
        let (title, text) = gate_text(&Gate::Locked(folder.clone(), owner("Studio")), "Air", now);
        assert_eq!(title, "Library in use");
        assert!(
            text.contains("open on Studio (opened 1 hour ago, last active just now)"),
            "{text}"
        );
        let (_, text) = gate_text(&Gate::Locked(folder.clone(), owner("Air")), "Air", now);
        assert!(text.contains("another rawlab window on this computer"), "{text}");
        let (title, _) = gate_text(&Gate::Choose, "Air", now);
        assert_eq!(title, "Choose a library");
        let (_, text) = gate_text(&Gate::Failed(folder, "disk full".into()), "Air", now);
        assert!(text.ends_with(": disk full"));
    }

    #[test]
    fn taking_over_names_the_other_computer_and_lost_edits() {
        assert_eq!(
            taken_over_status("Studio", false),
            "Studio opened this library, so rawlab stopped using it."
        );
        assert_eq!(
            taken_over_status("Studio", true),
            "Studio opened this library, so rawlab stopped using it. Your last edits were not saved."
        );
    }

    #[test]
    fn ages_read_naturally() {
        assert_eq!(ago(-5), "just now");
        assert_eq!(ago(59), "just now");
        assert_eq!(ago(60), "1 minute ago");
        assert_eq!(ago(150), "2 minutes ago");
        assert_eq!(ago(7_200), "2 hours ago");
        assert_eq!(ago(86_400 * 3), "3 days ago");
    }
}

mod import_window {
    use std::path::{Path, PathBuf};

    use rawlab_core::PhotoId;
    use rawlab_core::catalog::{CardPhoto, CopyReport, NewPhoto};

    use super::super::card_import::format_bytes;
    use super::super::*;

    fn card_photo(name: &str, size: u64, known: bool) -> CardPhoto {
        CardPhoto {
            photo: NewPhoto {
                path: PathBuf::from("/Volumes/CARD/DCIM/100MSDCF").join(name),
                file_size: size,
                ..Default::default()
            },
            thumbnail: None,
            already_imported: known,
        }
    }

    fn scanned() -> ImportDialog {
        let mut d = ImportDialog::new(vec![PathBuf::from("/Volumes/CARD")], None);
        d.start_scan(PathBuf::from("/Volumes/CARD"));
        d.scanned(
            Path::new("/Volumes/CARD"),
            vec![
                card_photo("a.ARW", 25_000_000, false),
                card_photo("b.ARW", 25_000_000, true),
                card_photo("c.ARW", 30_000_000, false),
            ],
            vec![(PathBuf::from("/Volumes/CARD/DCIM/bad.ARW"), "broken".into())],
        );
        d
    }

    #[test]
    fn a_single_card_is_read_at_once_and_copies_go_by_date() {
        let d = ImportDialog::new(vec![PathBuf::from("/Volumes/CARD")], None);
        assert_eq!(d.first_source(), Some(PathBuf::from("/Volumes/CARD")));
        assert_eq!((d.mode, &d.destination), (ImportMode::Copy, &Destination::ByDate));
        let two = ImportDialog::new(
            vec![PathBuf::from("/a"), PathBuf::from("/b")],
            Some(PathBuf::from("/x")),
        );
        assert_eq!(two.first_source(), None);
        // The folder picked last time is used again.
        assert_eq!(two.destination, Destination::Folder(PathBuf::from("/x")));
    }

    #[test]
    fn photos_already_in_the_library_start_unticked_and_stay_so() {
        let mut d = scanned();
        assert_eq!(
            (d.is_ticked(0), d.is_ticked(1), d.is_ticked(2)),
            (true, false, true)
        );
        d.set_ticked(1, true);
        assert!(!d.is_ticked(1));
        d.tick_all(false);
        assert!(!d.can_import());
        d.tick_all(true);
        let names: Vec<_> = d.selected().iter().map(|p| p.photo.path.clone()).collect();
        assert_eq!(names.len(), 2);
        assert!(d.can_import());
        assert_eq!(
            d.summary(),
            "2 of 3 photos selected (55 MB) · 1 already in the library · 1 could not be read"
        );
    }

    #[test]
    fn a_late_scan_of_another_source_is_ignored() {
        let mut d = scanned();
        d.start_scan(PathBuf::from("/Users/me/Desktop"));
        assert_eq!(d.summary(), "Reading...");
        assert!(!d.can_import());
        d.scanned(
            Path::new("/Volumes/CARD"),
            vec![card_photo("z.ARW", 1, false)],
            vec![],
        );
        assert!(d.scanning && d.photos.is_empty());
    }

    #[test]
    fn sizes_and_progress_read_naturally() {
        assert_eq!(format_bytes(512_000), "512 KB");
        assert_eq!(format_bytes(4_900_000_000), "4.9 GB");
        assert_eq!(format_bytes(25_000_000), "25 MB");
        assert_eq!(copy_fraction(50, 200), 0.25);
        assert_eq!(copy_fraction(0, 0), 1.0);
        assert_eq!(copy_fraction(300, 200), 1.0);
    }

    #[test]
    fn the_copy_result_says_where_photos_went_and_what_failed() {
        let library = Path::new("/Volumes/SSD/rawlab Library");
        let mut r = CopyReport {
            photos: vec![PhotoId(1), PhotoId(2)],
            bytes: 4_900_000_000,
            skipped: 18,
            ..Default::default()
        };
        r.folders.insert(library.join("Photos/2026/2026-12-14"));
        assert_eq!(
            copy_status(&r, library),
            "Copied 2 photos (4.9 GB) to Photos/2026/2026-12-14 · 18 already in the library"
        );
        r.folders.insert(library.join("Photos/2026/2026-12-15"));
        r.failed.push((
            PathBuf::from("/Volumes/CARD/DCIM/_DSC3.ARW"),
            "card read error".into(),
        ));
        r.cancelled = true;
        assert_eq!(
            copy_status(&r, library),
            "Import stopped after 2 photos (4.9 GB) into 2 folders · 18 already in the library · \
             1 failed: _DSC3.ARW: card read error"
        );
    }
}
