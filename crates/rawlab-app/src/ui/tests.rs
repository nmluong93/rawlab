//! Headless UI tests: draw the real panels with `egui_kittest`, act on widgets by their
//! accessible label (as a screen reader would) and check the editor state that results. No
//! window or GPU is needed. Every harness also checks that each input widget has a name.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;
use rawlab_core::PhotoLens;
use rawlab_core::export::{JpegSettings, Resize};

use crate::state::{EditorState, Slider};

use super::{PanelResponse, PanelState, develop_panel, export_dialog};

/// What the Develop panel test harness owns between frames.
struct Develop {
    editor: Option<EditorState>,
    lens: PhotoLens,
    panel: PanelState,
    response: PanelResponse,
}

fn develop(editor: Option<EditorState>) -> Harness<'static, Develop> {
    let state = Develop {
        editor,
        lens: PhotoLens::default(),
        panel: PanelState::default(),
        response: PanelResponse::default(),
    };
    Harness::builder().with_size([360.0, 2400.0]).build_ui_state(
        |ui, d: &mut Develop| {
            d.response = develop_panel(ui, d.editor.as_mut().map(|e| (e, &d.lens)), &mut d.panel);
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
fn white_balance_shows_custom_and_returns_to_as_shot() {
    let mut h = photo();
    h.run();
    h.get_by_label("As Shot");
    set_slider(&mut h, "Temp", 3000.0);
    assert!(!editor(&h).is_as_shot());

    h.get_by_label("Custom").click();
    h.run();
    assert!(editor(&h).is_as_shot());
    h.get_by_label("As Shot");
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
    settings: JpegSettings,
    busy: bool,
    open: bool,
    pressed: bool,
}

fn export(busy: bool) -> Harness<'static, Export> {
    let state = Export {
        settings: JpegSettings::default(),
        busy,
        open: true,
        pressed: false,
    };
    Harness::builder().with_size([600.0, 600.0]).build_ui_state(
        |ui, e: &mut Export| {
            if e.open {
                let ctx = ui.ctx().clone();
                e.pressed |= export_dialog(&ctx, &mut e.settings, (6000, 4000), e.busy, &mut e.open);
            }
        },
        state,
    )
}

#[test]
fn export_button_reports_a_press_and_keeps_the_dialog_open() {
    let mut h = export(false);
    h.run();
    h.get_by_label("Export...").click();
    h.run();
    assert!(h.state().pressed);
    assert!(h.state().open, "the shell closes it once the export starts");
}

#[test]
fn cancel_closes_the_export_dialog() {
    let mut h = export(false);
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert!(!h.state().open);
    assert!(!h.state().pressed);
}

#[test]
fn export_is_disabled_while_another_export_runs() {
    let mut h = export(true);
    h.run();
    h.get_by_label("Export...").click();
    h.run();
    assert!(!h.state().pressed);
}

#[test]
fn export_quality_and_resize_edit_the_settings() {
    let mut h = export(false);
    h.run();
    h.get_by_role_and_label(Role::Slider, "Quality:")
        .set_value_accesskit(60.0);
    h.run();
    assert_eq!(h.state().settings.quality, 60);

    h.get_by_role_and_label(Role::CheckBox, "Resize to Fit:").click();
    h.run();
    assert_ne!(h.state().settings.resize, Resize::None);
}
