//! Headless UI tests: draw the real panels with `egui_kittest`, act on widgets by their
//! accessible label (as a screen reader would) and check the editor state that results. No
//! window or GPU is needed. Every harness also checks that each input widget has a name.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use rawlab_core::PhotoLens;
use rawlab_core::export::Resize;

use crate::state::{EditorState, Slider};

use super::{
    ExportDialogAction, ExportDialogInfo, PanelPhoto, PanelResponse, PanelState, develop_panel, export_dialog,
};
use rawlab_core::presets::ExportOptions;

/// What the Develop panel test harness owns between frames.
struct Develop {
    editor: Option<EditorState>,
    lens: PhotoLens,
    /// The user's DCP profiles for the photo's camera.
    dcp_names: Vec<String>,
    panel: PanelState,
    response: PanelResponse,
}

fn develop(editor: Option<EditorState>) -> Harness<'static, Develop> {
    let state = Develop {
        editor,
        lens: PhotoLens::default(),
        dcp_names: Vec::new(),
        panel: PanelState::default(),
        response: PanelResponse::default(),
    };
    Harness::builder().with_size([360.0, 2400.0]).build_ui_state(
        |ui, d: &mut Develop| {
            d.response = develop_panel(
                ui,
                d.editor.as_mut().map(|e| PanelPhoto {
                    editor: e,
                    lens: &d.lens,
                    display: (6000, 4000),
                    dcp_names: &d.dcp_names,
                }),
                &mut d.panel,
            );
        },
        state,
    )
}

fn photo() -> Harness<'static, Develop> {
    develop(Some(EditorState::new(5200.0, 4.0)))
}

fn editor<'h>(h: &'h Harness<'_, Develop>) -> &'h EditorState {
    h.state().editor.as_ref().expect("a photo is open")
}

/// Set the first slider labelled `label` the way assistive tech does.
fn set_slider(h: &mut Harness<'_, Develop>, label: &str, value: f64) {
    h.get_all_by_role_and_label(Role::Slider, label)
        .next()
        .expect("slider")
        .set_value_accesskit(value);
    h.run();
}

#[test]
fn panel_without_photo_says_so() {
    let mut h = develop(None);
    h.run();
    h.get_by_label("No photo open.");
    assert!(h.query_by_label("Undo").is_none());
}

#[test]
fn every_slider_in_the_panel_has_a_name() {
    let mut h = photo();
    h.run();
    // The harness panics on unnamed input widgets; this also checks a few by name.
    for label in [
        "Temp", "Tint", "Exposure", "Contrast", "Texture", "Dehaze", "Midpoint",
    ] {
        h.get_all_by_role_and_label(Role::Slider, label)
            .next()
            .expect(label);
    }
}

#[test]
fn moving_exposure_changes_the_recipe_and_undo_restores_it() {
    let mut h = photo();
    h.run();
    set_slider(&mut h, "Exposure", 1.5);
    assert_eq!(editor(&h).recipe().exposure, 1.5);
    assert!(editor(&h).can_undo());

    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(editor(&h).recipe().exposure, 0.0);

    h.get_by_label("Redo").click();
    h.run();
    assert_eq!(editor(&h).recipe().exposure, 1.5);
}

#[test]
fn reset_all_clears_every_edit() {
    let mut h = photo();
    h.run();
    set_slider(&mut h, "Contrast", 40.0);
    set_slider(&mut h, "Vibrance", -20.0);
    assert_ne!(editor(&h).value(Slider::Contrast), 0.0);

    h.get_by_label("Reset all").click();
    h.run();
    assert_eq!(editor(&h).value(Slider::Contrast), 0.0);
    assert_eq!(editor(&h).value(Slider::Vibrance), 0.0);
}

#[test]
fn drawing_an_off_grid_white_balance_is_not_an_edit() {
    // Real as-shot values are rarely on the slider grid (Temperature steps by 50 K, Tint by 1).
    let mut h = develop(Some(EditorState::new(5237.4, 4.37)));
    h.run();
    h.run();
    assert!(editor(&h).is_as_shot());
    assert!(
        !editor(&h).can_undo(),
        "{:?}",
        editor(&h)
            .history()
            .steps()
            .iter()
            .map(|s| &s.label)
            .collect::<Vec<_>>()
    );
    // A real move still edits.
    set_slider(&mut h, "Temp", 6000.0);
    assert!(!editor(&h).is_as_shot());
}

#[test]
fn old_photos_offer_the_process_version_update() {
    let old = rawlab_core::EditRecipe {
        process_version: 1,
        ..Default::default()
    };
    let mut h = develop(Some(EditorState::new(5200.0, 4.0).with_recipe_for_test(old)));
    h.run();
    h.get_by_label("Update to process version 5").click();
    h.run();
    assert!(!editor(&h).has_old_process());
    assert!(h.query_by_label("Update to process version 5").is_none());
}

#[test]
fn current_photos_show_no_process_version_update() {
    let mut h = photo();
    h.run();
    assert!(h.query_by_label("Update to process version 5").is_none());
}

#[test]
fn white_balance_menu_returns_to_as_shot() {
    let mut h = photo();
    h.run();
    assert!(editor(&h).is_as_shot());
    set_slider(&mut h, "Temp", 3000.0);
    assert!(!editor(&h).is_as_shot());

    h.get_by_label("White balance").click();
    h.run();
    h.get_by_label("As Shot").click();
    h.run();
    assert!(editor(&h).is_as_shot());
}

#[test]
fn remove_chromatic_aberration_checkbox_edits_the_lens_recipe() {
    let mut h = photo();
    h.run();
    assert!(!editor(&h).recipe().lens.remove_ca);
    h.get_by_label("Remove Chromatic Aberration").click();
    h.run();
    assert!(editor(&h).recipe().lens.remove_ca);
}

#[test]
fn hovering_a_presence_slider_with_guides_asks_for_them() {
    let mut h = photo();
    h.run();
    assert!(!h.state().response.prepare_guides);
    h.get_all_by_role_and_label(Role::Slider, "Clarity")
        .next()
        .expect("slider")
        .hover();
    h.run();
    assert!(h.state().response.prepare_guides);
}

#[test]
fn hovering_shadows_asks_for_guides_from_process_version_5() {
    let mut h = photo();
    h.run();
    h.get_all_by_role_and_label(Role::Slider, "Shadows")
        .next()
        .expect("slider")
        .hover();
    h.run();
    assert!(h.state().response.prepare_guides);
}

#[test]
fn color_mixer_tabs_switch_the_sliders() {
    let mut h = photo();
    h.run();
    // Hue is open first: moving "Red" edits the red hue.
    set_slider(&mut h, "Red", 30.0);
    let hue = editor(&h).recipe().clone();
    h.get_by_role_and_label(Role::Button, "Luminance").click();
    h.run();
    set_slider(&mut h, "Red", -30.0);
    assert_ne!(*editor(&h).recipe(), hue, "the luminance tab edits another field");
    assert_eq!(
        editor(&h).value(Slider::Hsl(0, crate::state::HslChannel::Hue)),
        30.0
    );
}

#[test]
fn clicking_the_tone_curve_adds_a_point() {
    let mut h = photo();
    h.run();
    let before = editor(&h).curve_points(crate::state::CurveChannel::Rgb).len();
    let rect = h.get_by_label("Tone curve").rect();
    // Away from the diagonal, so the click does not land on an existing point.
    h.get_by_label("Tone curve").hover();
    h.run();
    h.hover_at(rect.center() + egui::vec2(rect.width() * 0.2, 0.0));
    h.drag_at(rect.center() + egui::vec2(rect.width() * 0.2, 0.0));
    h.drop_at(rect.center() + egui::vec2(rect.width() * 0.2, 0.0));
    h.run();
    let after = editor(&h).curve_points(crate::state::CurveChannel::Rgb).len();
    assert_eq!(after, before + 1);
}

/// What the Export dialog harness owns between frames.
struct Export {
    options: ExportOptions,
    busy: bool,
    open: bool,
    preset_name: String,
    action: Option<ExportDialogAction>,
}

fn export(busy: bool) -> Harness<'static, Export> {
    let state = Export {
        options: ExportOptions::default(),
        busy,
        open: true,
        preset_name: String::new(),
        action: None,
    };
    Harness::builder().with_size([700.0, 900.0]).build_ui_state(
        |ui, e: &mut Export| {
            if e.open {
                let ctx = ui.ctx().clone();
                let info = ExportDialogInfo {
                    count: 1,
                    full: Some((6000, 4000)),
                    example: "DSC01234.jpg".to_string(),
                    busy: e.busy,
                };
                let action = export_dialog(&ctx, &mut e.options, &info, &[], &mut e.preset_name, &mut e.open);
                e.action = e.action.or(action);
            }
        },
        state,
    )
}

#[test]
fn export_button_reports_a_press_and_keeps_the_dialog_open() {
    let mut h = export(false);
    h.run();
    h.get_by_role_and_label(Role::Button, "Export").click();
    h.run();
    assert_eq!(h.state().action, Some(ExportDialogAction::Export));
    assert!(h.state().open, "the shell closes it once the export starts");
}

#[test]
fn cancel_closes_the_export_dialog() {
    let mut h = export(false);
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert!(!h.state().open);
    assert_eq!(h.state().action, None);
}

#[test]
fn export_is_disabled_while_another_export_runs() {
    let mut h = export(true);
    h.run();
    h.get_by_role_and_label(Role::Button, "Export").click();
    h.run();
    assert_eq!(h.state().action, None);
}

#[test]
fn export_quality_and_resize_edit_the_settings() {
    let mut h = export(false);
    h.run();
    h.get_by_role_and_label(Role::Slider, "Quality:")
        .set_value_accesskit(60.0);
    h.run();
    assert_eq!(h.state().options.settings.quality, 60);

    h.get_by_role_and_label(Role::CheckBox, "Resize to Fit:").click();
    h.run();
    assert_ne!(h.state().options.settings.resize, Resize::None);
}

#[test]
fn every_symbol_the_ui_draws_has_a_glyph() {
    // egui panics (and a release build draws a box) for a character no bundled font has.
    // Keep this list in step with the symbols used in `ui/`.
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    let font = egui::FontId::proportional(14.0);
    for c in "🖊🗑⚑✖✏★☆—›·°×".chars() {
        assert!(ctx.fonts_mut(|f| f.has_glyph(&font, c)), "no glyph for {c}");
    }
}

#[test]
fn profile_menu_switches_the_camera_profile() {
    let mut h = photo();
    h.run();
    assert_eq!(editor(&h).recipe().profile, rawlab_core::Profile::Standard);
    h.get_by_label("Camera profile").click();
    h.run();
    h.get_by_label("Camera Matrix").click();
    h.run();
    assert_eq!(editor(&h).recipe().profile, rawlab_core::Profile::CameraMatrix);
}

#[test]
fn the_profile_menu_lists_this_cameras_dcps_and_notes_a_missing_one() {
    let mut h = photo();
    h.state_mut().dcp_names = vec!["Camera Vivid".into()];
    h.run();
    h.get_by_label("Camera profile").click();
    h.run();
    h.get_by_label("Camera Vivid").click();
    h.run();
    assert_eq!(
        editor(&h).recipe().profile,
        rawlab_core::Profile::Dcp {
            name: "Camera Vivid".into()
        }
    );
    assert!(h.query_by_label_contains("is not in this library").is_none());
    // The file is gone (another computer, or removed): say so.
    h.state_mut().dcp_names.clear();
    h.run();
    assert!(h.query_by_label_contains("is not in this library").is_some());
}

#[test]
fn import_profile_button_asks_the_app_to_import() {
    let mut h = photo();
    h.run();
    assert!(!h.state().response.import_profile);
    h.get_by_label("Import...").click();
    // The request lasts the frame of the click.
    h.step();
    assert!(h.state().response.import_profile);
}
