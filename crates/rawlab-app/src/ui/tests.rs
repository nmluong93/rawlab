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
    ExportDialogAction, ExportDialogInfo, LibraryChoice, PanelPhoto, PanelResponse, PanelState,
    capture_shortcut_key, develop_panel, export_dialog, library_menu, panels_menu, shortcuts_window,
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
    develop_at(editor, 360.0)
}

/// The Develop panel in a window `width` wide.
fn develop_at(editor: Option<EditorState>, width: f32) -> Harness<'static, Develop> {
    let state = Develop {
        editor,
        lens: PhotoLens::default(),
        dcp_names: Vec::new(),
        panel: PanelState::default(),
        response: PanelResponse::default(),
    };
    Harness::builder().with_size([width, 2400.0]).build_ui_state(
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
    h.get_by_label("Update to process version 6").click();
    h.run();
    assert!(!editor(&h).has_old_process());
    assert!(h.query_by_label("Update to process version 6").is_none());
}

#[test]
fn current_photos_show_no_process_version_update() {
    let mut h = photo();
    h.run();
    assert!(h.query_by_label("Update to process version 6").is_none());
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
fn color_grading_tabs_switch_the_wheel() {
    let mut h = photo();
    h.run();
    h.get_by_label("Color Grading").click();
    h.run();
    // Shadows is open first.
    h.get_all_by_role_and_label(Role::Button, "Highlights")
        .last()
        .expect("Highlights tab")
        .click();
    h.run();
    set_slider(&mut h, "Hue", 60.0);
    set_slider(&mut h, "Blending", 20.0);
    let g = editor(&h).recipe().color_grading;
    assert_eq!(g.highlights.hue, 60.0);
    assert_eq!(g.shadows.hue, 0.0);
    assert_eq!(g.blending, 20.0);
}

#[test]
fn calibration_section_edits_the_shadows_tint_and_primaries() {
    let mut h = photo();
    h.run();
    h.get_by_label("Calibration").click();
    h.run();
    // White balance has a "Tint" slider too; the Calibration one comes last.
    h.get_all_by_role_and_label(Role::Slider, "Tint")
        .last()
        .expect("shadows tint")
        .set_value_accesskit(25.0);
    h.run();
    // The first Hue slider in the section is the red primary's.
    set_slider(&mut h, "Hue", -30.0);
    let c = editor(&h).recipe().calibration;
    assert_eq!((c.shadows_tint, c.red_hue), (25.0, -30.0));
    assert!(editor(&h).is_as_shot(), "white balance untouched");
}

#[test]
fn effects_section_edits_vignetting_and_grain() {
    let mut h = photo();
    h.run();
    h.get_by_label("Effects").click();
    h.run();
    // The first "Amount" in the section is the vignette's, the last the grain's.
    h.get_all_by_role_and_label(Role::Slider, "Amount")
        .next()
        .expect("vignette amount")
        .set_value_accesskit(-40.0);
    h.run();
    h.get_all_by_role_and_label(Role::Slider, "Amount")
        .last()
        .expect("grain amount")
        .set_value_accesskit(30.0);
    h.run();
    set_slider(&mut h, "Roughness", 80.0);
    let e = editor(&h).recipe().effects;
    assert_eq!(
        (e.vignette_amount, e.grain_amount, e.grain_roughness),
        (-40.0, 30.0, 80.0)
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
fn export_color_space_and_metadata_edit_the_options() {
    let mut h = export(false);
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Copyright:").focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Copyright:")
        .type_text("© 2026 Luong");
    h.run();
    assert_eq!(h.state().options.metadata.copyright, "© 2026 Luong");

    h.get_by_label("Color Space:").click();
    h.run();
    h.get_by_label("Display P3").click();
    h.run();
    assert_eq!(
        h.state().options.settings.color_space,
        rawlab_core::export::OutputSpace::DisplayP3
    );

    h.get_by_label("Include:").click();
    h.run();
    h.get_by_label("All except camera info").click();
    h.run();
    assert_eq!(
        h.state().options.metadata.include,
        rawlab_core::export::MetadataInclude::AllExceptCameraInfo
    );
}

#[test]
fn choosing_tiff_shows_bit_depth_instead_of_quality() {
    use rawlab_core::export::{BitDepth, FileFormat};
    let mut h = export(false);
    h.run();
    assert!(h.query_by_label("Bit Depth:").is_none());
    h.get_by_label("Image Format:").click();
    h.run();
    h.get_by_label("TIFF").click();
    h.run();
    assert_eq!(h.state().options.settings.format, FileFormat::Tiff);
    assert!(h.query_by_label("Quality:").is_none(), "a TIFF has no quality");
    assert!(h.query_by_label("Limit File Size To:").is_none());
    h.get_by_label("Bit Depth:").click();
    h.run();
    h.get_by_label("8 bits/component").click();
    h.run();
    assert_eq!(h.state().options.settings.bit_depth, BitDepth::Eight);
}

#[test]
fn output_sharpening_turns_on_for_matte_paper_at_high() {
    use egui::accesskit::Role;
    use rawlab_core::export::{SharpenAmount, SharpenFor};
    let mut h = export(false);
    h.run();
    assert!(!h.state().options.settings.sharpening.on);
    h.get_by_role_and_label(Role::CheckBox, "Sharpen For:").click();
    h.run();
    assert!(h.state().options.settings.sharpening.on);
    h.get_by_role_and_label(Role::ComboBox, "Sharpen For:").click();
    h.run();
    h.get_by_label("Matte Paper").click();
    h.run();
    h.get_by_label("Amount:").click();
    h.run();
    h.get_by_label("High").click();
    h.run();
    let s = h.state().options.settings.sharpening;
    assert_eq!(
        (s.target, s.amount),
        (SharpenFor::MattePaper, SharpenAmount::High)
    );
}

/// The File menu with a library open at `/lib`, keeping the last choice.
fn file_menu(open: bool) -> Harness<'static, (rawlab_core::catalog::BackupSchedule, Option<LibraryChoice>)> {
    Harness::builder().with_size([500.0, 400.0]).build_ui_state(
        move |ui, (schedule, choice): &mut (rawlab_core::catalog::BackupSchedule, Option<LibraryChoice>)| {
            let lib = std::path::Path::new("/lib");
            if let Some(c) = library_menu(ui, open.then_some(lib), &[], false, *schedule, open) {
                *choice = Some(c);
            }
        },
        Default::default(),
    )
}

#[test]
fn the_file_menu_backs_up_the_catalog_and_sets_its_schedule() {
    use rawlab_core::catalog::BackupSchedule;
    let mut h = file_menu(true);
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Back up catalog now").click();
    h.run();
    assert_eq!(h.state().1, Some(LibraryChoice::BackUpNow));
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Back up catalog automatically").hover();
    h.run();
    h.get_by_label("Once a day").click();
    h.run();
    assert_eq!(
        h.state().1,
        Some(LibraryChoice::BackupSchedule(BackupSchedule::Daily))
    );
}

#[test]
fn the_file_menu_saves_metadata_to_files() {
    let mut h = file_menu(true);
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save metadata to files (Cmd+S)").click();
    h.run();
    assert_eq!(h.state().1, Some(LibraryChoice::SaveMetadata));
}

#[test]
fn backing_up_and_saving_metadata_need_an_open_library() {
    let mut h = file_menu(false);
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Back up catalog now").click();
    h.run();
    assert_eq!(h.state().1, None);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save metadata to files (Cmd+S)").click();
    h.run();
    assert_eq!(h.state().1, None);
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

/// A Library photo for the info panel and loupe bar tests.
fn library_photo() -> rawlab_core::CatalogPhoto {
    rawlab_core::CatalogPhoto {
        id: rawlab_core::PhotoId(1),
        path: "/rawlab-test-missing/DSC00001.ARW".into(),
        file_name: "DSC00001.ARW".into(),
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
    }
}

#[test]
fn clicking_a_color_label_in_the_info_panel_sets_it_and_again_clears_it() {
    use rawlab_core::ColorLabel;
    struct Info {
        photo: rawlab_core::CatalogPhoto,
        mark: Option<crate::state::Mark>,
    }
    let mut h = Harness::builder().with_size([320.0, 500.0]).build_ui_state(
        |ui, s: &mut Info| {
            let mut input = String::new();
            if let Some(super::InfoAction::Mark(m)) =
                super::photo_info(ui, Some(&s.photo), false, &mut input, 1)
            {
                m.apply(&mut s.photo);
                s.mark = Some(m);
            }
        },
        Info {
            photo: library_photo(),
            mark: None,
        },
    );
    h.run();
    h.get_by_label("Green").click();
    h.run();
    assert_eq!(h.state().photo.label, ColorLabel::Green);
    h.get_by_label("Green").click();
    h.run();
    assert_eq!(h.state().mark, Some(crate::state::Mark::Label(ColorLabel::None)));
    assert_eq!(h.state().photo.label, ColorLabel::None);
}

#[test]
fn the_label_filter_shows_one_color_or_unlabeled_photos() {
    use crate::state::LibraryFilter;
    use rawlab_core::ColorLabel;
    let mut h = Harness::builder().with_size([800.0, 400.0]).build_ui_state(
        |ui, f: &mut LibraryFilter| {
            if let Some(new) = super::filter_bar(ui, f, &[]) {
                *f = new;
            }
        },
        LibraryFilter::default(),
    );
    h.run();
    h.get_by_label("Label filter").click();
    h.run();
    h.get_by_label("Blue").click();
    h.run();
    assert_eq!(h.state().label, Some(ColorLabel::Blue));
    h.get_by_label("Label filter").click();
    h.run();
    h.get_by_label("No label").click();
    h.run();
    assert_eq!(h.state().label, Some(ColorLabel::None));
}

#[test]
fn the_loupe_bar_shows_the_photo_and_switches_auto_advance() {
    struct Bar {
        loupe: crate::state::Loupe,
        photo: rawlab_core::CatalogPhoto,
        action: Option<super::LibraryAction>,
    }
    let mut photo = library_photo();
    photo.rating = 3;
    photo.label = rawlab_core::ColorLabel::Red;
    let mut h = Harness::builder().with_size([800.0, 60.0]).build_ui_state(
        |ui, b: &mut Bar| {
            if let Some(a) = super::loupe_bar(ui, &mut b.loupe, Some(&b.photo)) {
                b.action = Some(a);
            }
        },
        Bar {
            loupe: crate::state::Loupe::default(),
            photo,
            action: None,
        },
    );
    h.run();
    h.get_by_label("DSC00001.ARW");
    h.get_by_label("★★★☆☆");
    h.get_by_label("Red");
    assert!(!h.state().loupe.auto_advance);
    h.get_by_label("Auto advance").click();
    h.run();
    assert!(h.state().loupe.auto_advance);
    h.get_by_label("Grid").click();
    h.run();
    assert!(matches!(h.state().action, Some(super::LibraryAction::Grid)));
}

#[test]
fn the_compare_bar_and_panes_report_what_was_clicked() {
    use super::{CompareAction, LibraryAction, PaneImage, compare_bar, compare_pane};
    #[derive(Default)]
    struct Pair {
        action: Option<CompareAction>,
        clicked: Option<&'static str>,
    }
    let select = library_photo();
    let mut candidate = library_photo();
    candidate.file_name = "DSC00002.ARW".into();
    let mut h = Harness::builder().with_size([900.0, 400.0]).build_ui_state(
        move |ui, p: &mut Pair| {
            if let Some(a) = compare_bar(ui, Some(&select), Some(&candidate)) {
                p.action = Some(a);
            }
            ui.columns(2, |cols| {
                if compare_pane(&mut cols[0], "Select", Some(&select), PaneImage::Pending, false) {
                    p.clicked = Some("Select");
                }
                if compare_pane(
                    &mut cols[1],
                    "Candidate",
                    Some(&candidate),
                    PaneImage::Failed,
                    true,
                ) {
                    p.clicked = Some("Candidate");
                }
            });
        },
        Pair::default(),
    );
    h.run();
    h.get_by_label("Swap").click();
    h.run();
    assert_eq!(h.state().action, Some(CompareAction::Swap));
    h.get_by_label("Make select").click();
    h.run();
    assert_eq!(h.state().action, Some(CompareAction::Promote));
    h.get_by_label("Grid").click();
    h.run();
    assert_eq!(
        h.state().action,
        Some(CompareAction::Library(LibraryAction::Grid))
    );
    h.get_by_label("Select photo").click();
    h.run();
    assert_eq!(h.state().clicked, Some("Select"));
    h.get_by_label("DSC00002.ARW");
}

#[test]
fn the_spot_removal_section_edits_the_selected_spot() {
    use rawlab_core::recipe::{Spot, SpotMode};
    let mut h = photo();
    h.run();
    h.get_by_label("Spot Removal").click();
    h.run();
    h.get_by_label("Remove spots on the photo (Q)").click();
    h.run();
    assert!(h.state().panel.spots.active);
    // Masks and spots never edit the photo at the same time.
    h.state_mut().panel.masks.active = true;
    h.get_by_label("Remove spots on the photo (Q)").click();
    h.run();
    h.get_by_label("Remove spots on the photo (Q)").click();
    h.run();
    assert!(h.state().panel.spots.active && !h.state().panel.masks.active);
    let st = h.state_mut().editor.as_mut().expect("a photo is open");
    st.set_spots(vec![Spot::default()], true);
    h.state_mut().panel.spots.selected = Some(0);
    h.run();
    h.get_by_label("Clone").click();
    h.run();
    assert_eq!(editor(&h).recipe().spots[0].mode, SpotMode::Clone);
    set_slider(&mut h, "Size", 5.0);
    assert!((editor(&h).recipe().spots[0].radius - 0.05).abs() < 1e-4);
    set_slider(&mut h, "Opacity", 40.0);
    assert!((editor(&h).recipe().spots[0].opacity - 0.4).abs() < 1e-4);
    h.get_by_label("1 spot");
    h.get_by_label("Delete spot").click();
    h.run();
    assert!(editor(&h).recipe().spots.is_empty());
    h.get_by_label("No spots");
}

#[test]
fn the_masks_section_sets_amount_and_range() {
    use crate::state::{linear_from_drag, new_mask};
    use rawlab_core::recipe::MaskRange;
    let mut h = photo();
    h.run();
    h.get_by_label("Masks").click();
    h.run();
    let st = h.state_mut().editor.as_mut().expect("a photo is open");
    st.set_masks(
        vec![new_mask(linear_from_drag([0.5, 0.0], [0.5, 0.5]), &[])],
        true,
    );
    h.state_mut().panel.masks.selected = Some(0);
    h.run();
    set_slider(&mut h, "Amount", 40.0);
    assert_eq!(editor(&h).recipe().masks[0].refine.amount, 40.0);
    h.get_by_label("Luminance range").click();
    h.run();
    assert_eq!(editor(&h).recipe().masks[0].refine.range, MaskRange::LUMINANCE);
    set_slider(&mut h, "Dark limit", 25.0);
    assert!(matches!(
        editor(&h).recipe().masks[0].refine.range,
        MaskRange::Luminance {
            low: 25.0,
            high: 100.0,
            ..
        }
    ));
    h.get_by_label("Color range").click();
    h.run();
    set_slider(&mut h, "Hue", 210.0);
    assert_eq!(
        editor(&h).recipe().masks[0].refine.range,
        MaskRange::Color {
            hue: 210.0,
            width: 30.0
        }
    );
    assert!(
        h.query_by_label("Dark limit").is_none(),
        "only the color range's sliders"
    );
    h.get_by_label("Whole mask").click();
    h.run();
    assert_eq!(editor(&h).recipe().masks[0].refine.range, MaskRange::None);
    assert_eq!(editor(&h).recipe().masks[0].refine.amount, 40.0, "amount kept");
}

#[test]
fn the_masks_section_sets_tone_and_detail() {
    use crate::state::{MaskTool, linear_from_drag, new_mask};
    // The masks section alone: the Basic panel and the tone curve have sliders with these
    // names too.
    let mut st = EditorState::new(5200.0, 4.0);
    st.set_masks(
        vec![new_mask(linear_from_drag([0.5, 0.0], [0.5, 0.5]), &[])],
        true,
    );
    let tool = MaskTool {
        selected: Some(0),
        ..MaskTool::default()
    };
    let mut h = Harness::builder().with_size([360.0, 1200.0]).build_ui_state(
        |ui, (st, tool): &mut (EditorState, MaskTool)| super::masks_panel::masks_section(ui, st, tool),
        (st, tool),
    );
    h.run();
    h.get_by_label("Masks").click();
    h.run();
    for (label, value) in [
        ("Highlights", -40.0),
        ("Shadows", 30.0),
        ("Clarity", 25.0),
        ("Dehaze", 15.0),
    ] {
        h.get_by_role_and_label(Role::Slider, label)
            .set_value_accesskit(value);
        h.run();
    }
    let a = h.state().0.recipe().masks[0].amounts;
    assert_eq!(
        (a.highlights, a.shadows, a.clarity, a.dehaze),
        (-40.0, 30.0, 25.0, 15.0)
    );
    assert_eq!(h.state().0.recipe().clarity, 0.0, "global slider untouched");
}

#[test]
fn the_presets_section_offers_lightroom_import_and_applies_presets() {
    use rawlab_core::presets::Preset;
    let presets = vec![Preset {
        name: "Warm".into(),
        groups: vec![rawlab_core::SettingGroup::WhiteBalance],
        settings: rawlab_core::EditRecipe::default(),
        lightroom: None,
    }];
    let mut h = Harness::builder().with_size([360.0, 400.0]).build_ui_state(
        |ui, (presets, action): &mut (Vec<Preset>, Option<super::PresetAction>)| {
            if let Some(a) = super::presets_section(ui, presets) {
                *action = Some(a);
            }
        },
        (presets, None),
    );
    h.run();
    h.get_by_label("Presets").click();
    h.run();
    h.get_by_label("Import Lightroom presets...").click();
    h.run();
    assert_eq!(h.state().1, Some(super::PresetAction::ImportLightroom));
    h.get_by_label("Warm").click();
    h.run();
    assert_eq!(h.state().1, Some(super::PresetAction::Apply(0)));
}

#[test]
fn keywords_are_added_and_removed_in_the_info_panel() {
    use crate::state::KeywordEdit;
    struct Info {
        photo: rawlab_core::CatalogPhoto,
        input: String,
        edits: Vec<KeywordEdit>,
    }
    let mut photo = library_photo();
    photo.keywords = vec!["Beach".into()];
    let mut h = Harness::builder().with_size([320.0, 600.0]).build_ui_state(
        |ui, s: &mut Info| {
            if let Some(super::InfoAction::Keywords(edit)) =
                super::photo_info(ui, Some(&s.photo), false, &mut s.input, 2)
            {
                edit.apply(&mut s.photo, &[]);
                s.edits.push(edit);
            }
        },
        Info {
            photo,
            input: String::new(),
            edits: Vec::new(),
        },
    );
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Keywords").focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Keywords")
        .type_text("sunset, family trip");
    h.run();
    h.get_by_label("Add").click();
    h.run();
    assert_eq!(
        h.state().edits,
        [KeywordEdit::Add(vec!["sunset".into(), "family trip".into()])]
    );
    assert!(h.state().input.is_empty(), "the field clears after adding");
    assert_eq!(h.state().photo.keywords, ["Beach", "family trip", "sunset"]);
    h.get_by_label("Remove Beach").click();
    h.run();
    assert_eq!(h.state().edits.last(), Some(&KeywordEdit::Remove("Beach".into())));
    assert_eq!(h.state().photo.keywords, ["family trip", "sunset"]);
}

#[test]
fn the_keyword_filter_lists_the_catalog_keywords() {
    use crate::state::LibraryFilter;
    let keywords = vec![("Beach".to_string(), 3), ("Zoo".to_string(), 1)];
    let mut h = Harness::builder().with_size([900.0, 400.0]).build_ui_state(
        move |ui, f: &mut LibraryFilter| {
            if let Some(new) = super::filter_bar(ui, f, &keywords) {
                *f = new;
            }
        },
        LibraryFilter::default(),
    );
    h.run();
    h.get_by_label("Keyword filter").click();
    h.run();
    h.get_by_label("Beach (3)").click();
    h.run();
    assert_eq!(h.state().keyword.as_deref(), Some("Beach"));
}

#[test]
fn the_sort_bar_sets_fields_and_directions_in_turn() {
    use crate::state::{LibrarySort, SortField, SortKey};
    let mut h = Harness::builder().with_size([900.0, 200.0]).build_ui_state(
        |ui, s: &mut LibrarySort| {
            if let Some(new) = super::sort_bar(ui, s) {
                *s = new;
            }
        },
        LibrarySort::default(),
    );
    h.run();
    assert!(
        h.query_by_label("Sort field 3").is_none(),
        "one key, so one more is offered"
    );
    h.get_by_label("Sort field 1").click();
    h.run();
    h.get_by_label("Rating").click();
    h.run();
    h.get_by_label("Sort direction 1").click();
    h.run();
    h.get_by_label("descending").click();
    h.run();
    h.get_by_label("Sort field 2").click();
    h.run();
    h.get_by_label("Capture time").click();
    h.run();
    assert_eq!(
        h.state().keys,
        [
            SortKey::new(SortField::Rating, true),
            SortKey::new(SortField::CaptureTime, false)
        ]
    );
    h.get_by_label("Sort field 2").click();
    h.run();
    h.get_by_label("None").click();
    h.run();
    assert_eq!(h.state().keys, [SortKey::new(SortField::Rating, true)]);
}

#[test]
fn collections_are_shown_created_and_renamed_in_the_panel() {
    use rawlab_core::catalog::{Collection, CollectionId};

    use crate::state::{CollectionAction, CollectionDraft};
    struct Panel {
        list: Vec<(Collection, usize)>,
        draft: CollectionDraft,
        actions: Vec<CollectionAction>,
    }
    let alps = Collection::manual(CollectionId(3), "Alps");
    let mut h = Harness::builder().with_size([260.0, 500.0]).build_ui_state(
        |ui, s: &mut Panel| {
            if let Some(a) = super::collections_panel(ui, &s.list, None, 10, 2, &mut s.draft) {
                s.actions.push(a);
            }
        },
        Panel {
            list: vec![(alps.clone(), 4)],
            draft: CollectionDraft::default(),
            actions: Vec::new(),
        },
    );
    h.run();
    h.get_by_label("Alps (4)").click();
    h.run();
    assert_eq!(h.state().actions, [CollectionAction::Show(Some(alps.id))]);
    h.get_by_label("All photographs (10)").click();
    h.run();
    h.get_by_label("New collection...").click();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Collection name")
        .focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Collection name")
        .type_text("Portfolio");
    h.run();
    assert!(h.state().draft.with_selection, "the selection goes in by default");
    h.get_by_label("Include the 2 selected photos").click();
    h.run();
    h.get_by_label("Create").click();
    h.run();
    assert_eq!(
        h.state().actions[1..],
        [
            CollectionAction::Show(None),
            CollectionAction::Create {
                name: "Portfolio".into(),
                with_selection: false
            }
        ]
    );
    h.state_mut().draft.start_rename(&alps);
    h.run();
    h.get_by_role_and_label(Role::TextInput, "New name").focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "New name")
        .type_text(" 2024");
    h.run();
    h.get_by_label("Rename").click();
    h.run();
    assert_eq!(
        h.state().actions.last(),
        Some(&CollectionAction::Rename(alps.id, "Alps 2024".into()))
    );
}

#[test]
fn a_collection_menu_adds_removes_and_deletes_after_asking() {
    use rawlab_core::catalog::{Collection, CollectionId};

    use crate::state::{CollectionAction, CollectionDraft};
    struct Panel {
        list: Vec<(Collection, usize)>,
        selected: usize,
        draft: CollectionDraft,
        actions: Vec<CollectionAction>,
    }
    let alps = Collection::manual(CollectionId(3), "Alps");
    let id = alps.id;
    let mut h = Harness::builder().with_size([300.0, 500.0]).build_ui_state(
        |ui, s: &mut Panel| {
            if let Some(a) =
                super::collections_panel(ui, &s.list, Some(CollectionId(3)), 10, s.selected, &mut s.draft)
            {
                s.actions.push(a);
            }
        },
        Panel {
            list: vec![(alps, 4)],
            selected: 2,
            draft: CollectionDraft::default(),
            actions: Vec::new(),
        },
    );
    h.run();
    for (item, want) in [
        ("Add 2 selected photos", CollectionAction::AddSelected(id)),
        ("Remove 2 selected photos", CollectionAction::RemoveSelected(id)),
    ] {
        h.get_by_label("Alps (4)").click_secondary();
        h.run();
        h.get_by_label(item).click();
        h.run();
        assert_eq!(h.state().actions.last(), Some(&want), "{item}");
    }
    h.get_by_label("Remove from collection").click();
    h.run();
    assert_eq!(
        h.state().actions.last(),
        Some(&CollectionAction::RemoveSelected(id))
    );

    h.get_by_label("Alps (4)").click_secondary();
    h.run();
    h.get_by_label("Delete...").click();
    h.run();
    let before = h.state().actions.len();
    assert_eq!(h.state().draft.deleting, Some(id), "it asks first");
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(
        (h.state().actions.len(), h.state().draft.deleting),
        (before, None)
    );
    h.state_mut().draft.start_delete(id);
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(h.state().actions.last(), Some(&CollectionAction::Delete(id)));

    // Nothing selected: the selection controls are off.
    h.state_mut().selected = 0;
    h.run();
    let before = h.state().actions.len();
    h.get_by_label("Remove from collection").click();
    h.run();
    h.get_by_label("Alps (4)").click_secondary();
    h.run();
    h.get_by_label("Add 0 selected photos").click();
    h.run();
    assert_eq!(h.state().actions.len(), before);
}

#[test]
fn the_smart_editor_builds_rules_row_by_row() {
    use rawlab_core::catalog::{Compare, Matching, Rule, TextMatch};

    use crate::state::SmartDraft;
    struct Editor {
        draft: SmartDraft,
        answers: Vec<super::SmartEditorAnswer>,
    }
    let mut h = Harness::builder().with_size([640.0, 500.0]).build_ui_state(
        |ui, s: &mut Editor| {
            if let Some(a) = super::smart_editor(ui, &mut s.draft) {
                s.answers.push(a);
            }
        },
        Editor {
            draft: SmartDraft::new(),
            answers: Vec::new(),
        },
    );
    h.run();
    h.get_by_label("Save").click();
    h.run();
    assert!(h.state().answers.is_empty(), "no name yet");
    h.get_by_role_and_label(Role::TextInput, "Name").focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Name")
        .type_text("Best beach");
    h.run();

    h.get_by_label("Photos that match").click();
    h.run();
    h.get_by_label("any of these rules").click();
    h.run();
    h.get_by_label("Rule 1 stars").click();
    h.run();
    h.get_by_label("4 stars").click();
    h.run();

    h.get_by_label("Add rule").click();
    h.run();
    h.get_by_label("Rule 2 field").click();
    h.run();
    h.get_by_label("Keyword").click();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Rule 2 text").focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Rule 2 text")
        .type_text("beach");
    h.run();

    h.get_by_label("Add rule").click();
    h.run();
    h.get_by_label("Remove rule 3").click();
    h.run();
    h.get_by_label("Save").click();
    h.run();
    let s = h.state();
    assert_eq!(s.answers, [super::SmartEditorAnswer::Save]);
    assert_eq!(s.draft.name, "Best beach");
    assert_eq!(s.draft.rules.matching, Matching::Any);
    assert_eq!(
        s.draft.rules.rules,
        [
            Rule::Rating {
                compare: Compare::AtLeast,
                stars: 4
            },
            Rule::Keyword {
                text: TextMatch::Contains,
                value: "beach".into()
            }
        ]
    );
}

#[test]
fn a_smart_collection_offers_its_rules_not_add_and_remove() {
    use rawlab_core::catalog::{Collection, CollectionId, CollectionKind, SmartRules};

    use crate::state::CollectionDraft;
    struct Panel {
        list: Vec<(Collection, usize)>,
        draft: CollectionDraft,
    }
    let smart = Collection {
        kind: CollectionKind::Smart(SmartRules::default()),
        ..Collection::manual(CollectionId(5), "Picks")
    };
    let mut h = Harness::builder().with_size([300.0, 500.0]).build_ui_state(
        |ui, s: &mut Panel| {
            super::collections_panel(ui, &s.list, Some(CollectionId(5)), 10, 2, &mut s.draft);
        },
        Panel {
            list: vec![(smart, 3)],
            draft: CollectionDraft::default(),
        },
    );
    h.run();
    assert!(h.query_by_label("Remove from collection").is_none());
    h.get_by_label("Picks (3)").click_secondary();
    h.run();
    assert!(h.query_by_label("Add 2 selected photos").is_none());
    h.get_by_label("Edit rules...").click();
    h.run();
    assert_eq!(
        h.state().draft.smart.as_ref().and_then(|d| d.editing),
        Some(CollectionId(5))
    );
    // Rules from a newer build: no editing, and no adding by hand.
    h.state_mut().list[0].0.kind = CollectionKind::Unreadable;
    h.state_mut().draft = CollectionDraft::default();
    h.run();
    h.get_by_label("Picks (3)").click_secondary();
    h.run();
    assert!(h.query_by_label("Edit rules...").is_none());
    assert!(h.query_by_label("Add 2 selected photos").is_none());
    h.get_by_label("Rules this version cannot read");
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("New smart collection...").click();
    h.run();
    assert_eq!(h.state().draft.smart.as_ref().map(|d| d.editing), Some(None));
}

#[test]
fn the_info_panel_says_which_version_a_photo_is() {
    let mut photo = library_photo();
    photo.copy = Some((rawlab_core::PhotoId(1), "Copy 2".into()));
    let mut input = String::new();
    let mut h = Harness::builder().with_size([320.0, 600.0]).build_ui(move |ui| {
        super::photo_info(ui, Some(&photo), false, &mut input, 1);
    });
    h.run();
    h.get_by_label("Virtual copy: Copy 2");
}

#[test]
fn the_grid_menu_makes_a_virtual_copy() {
    use crate::state::{LibraryState, ThumbCache};

    use super::LibraryAction;
    struct Grid {
        library: LibraryState,
        thumbs: ThumbCache<egui::TextureHandle>,
        action: Option<LibraryAction>,
    }
    let mut library = LibraryState::default();
    library.set_photos(vec![library_photo()], |_| true);
    let mut h = Harness::builder().with_size([600.0, 500.0]).build_ui_state(
        |ui, s: &mut Grid| {
            let out = super::library_grid(ui, &s.library, &mut s.thumbs, true);
            if out.action.is_some() {
                s.action = out.action;
            }
        },
        Grid {
            library,
            thumbs: ThumbCache::new(4),
            action: None,
        },
    );
    h.run();
    h.get_by_label("DSC00001.ARW").click_secondary();
    h.run();
    h.get_by_label("Create virtual copy (Cmd+')").click();
    h.run();
    assert_eq!(
        h.state().action,
        Some(LibraryAction::VirtualCopy(rawlab_core::PhotoId(1)))
    );
}

#[test]
fn the_grid_menu_merges_two_or_more_selected_photos() {
    use crate::state::{LibraryState, MergeKind, ThumbCache};

    use super::LibraryAction;
    struct Grid {
        library: LibraryState,
        thumbs: ThumbCache<egui::TextureHandle>,
        action: Option<LibraryAction>,
    }
    let mut second = library_photo();
    second.id = rawlab_core::PhotoId(2);
    second.file_name = "DSC00002.ARW".into();
    second.path = "/rawlab-test-missing/DSC00002.ARW".into();
    let mut library = LibraryState::default();
    library.set_photos(vec![library_photo(), second], |_| true);
    library.select(Some(rawlab_core::PhotoId(1)));
    let mut h = Harness::builder().with_size([600.0, 500.0]).build_ui_state(
        |ui, s: &mut Grid| {
            let out = super::library_grid(ui, &s.library, &mut s.thumbs, true);
            if out.action.is_some() {
                s.action = out.action;
            }
        },
        Grid {
            library,
            thumbs: ThumbCache::new(4),
            action: None,
        },
    );
    h.run();
    // One photo selected: the merge items are there but do nothing.
    h.get_by_label("DSC00001.ARW").click_secondary();
    h.run();
    h.get_by_label("Merge to HDR").click();
    h.run();
    assert_eq!(h.state().action, None);
    h.key_press(egui::Key::Escape);
    h.run();
    h.state_mut().library.toggle(rawlab_core::PhotoId(2));
    h.run();
    h.get_by_label("DSC00002.ARW").click_secondary();
    h.run();
    h.get_by_label("Merge to Panorama").click();
    h.run();
    assert_eq!(h.state().action, Some(LibraryAction::Merge(MergeKind::Panorama)));
}

#[test]
fn ai_mask_buttons_ask_for_a_mask_and_an_ai_mask_can_be_inverted() {
    use rawlab_core::recipe::{AiTarget, Coverage, MaskShape};

    use crate::state::{EditorState, MaskTool, new_mask};
    let mut st = EditorState::new(5200.0, 4.0);
    let shape = MaskShape::Ai {
        target: AiTarget::Sky,
        coverage: Coverage {
            width: 1,
            height: 1,
            values: vec![255],
        },
        invert: false,
    };
    st.set_masks(vec![new_mask(shape, &[])], true);
    let tool = MaskTool {
        selected: Some(0),
        ..MaskTool::default()
    };
    let mut h = Harness::builder().with_size([360.0, 1200.0]).build_ui_state(
        |ui, (st, tool): &mut (EditorState, MaskTool)| super::masks_panel::masks_section(ui, st, tool),
        (st, tool),
    );
    h.run();
    h.get_by_label("Masks").click();
    h.run();
    h.get_by_label("+ Subject").click();
    h.run();
    assert_eq!(h.state().1.ai_request, Some(AiTarget::Subject));
    h.get_by_label("Invert (everything else)").click();
    h.run();
    let inverted = matches!(
        h.state().0.recipe().masks[0].shape,
        MaskShape::Ai { invert: true, .. }
    );
    assert!(inverted);
    // While one runs, the buttons wait.
    h.state_mut().1.ai_request = None;
    h.state_mut().1.ai_running = Some(AiTarget::Subject);
    // The spinner keeps asking for frames, so step instead of waiting for quiet.
    h.run_steps(2);
    h.get_by_label("+ Sky").click();
    h.run_steps(2);
    assert_eq!(h.state().1.ai_request, None);
}

/// The shortcuts window, open, with its keymap and editor.
fn shortcuts() -> Harness<'static, (bool, crate::state::Keymap, crate::state::ShortcutEditor, bool)> {
    Harness::builder().with_size([600.0, 1400.0]).build_ui_state(
        |ui, (open, keymap, editor, changed)| {
            let ctx = ui.ctx().clone();
            *changed |= capture_shortcut_key(&ctx, keymap, editor);
            *changed |= shortcuts_window(&ctx, open, keymap, editor);
        },
        (true, Default::default(), Default::default(), false),
    )
}

#[test]
fn the_shortcuts_window_changes_a_key_and_resets_it() {
    use crate::state::{Command, KeyCombo};
    let mut h = shortcuts();
    h.run();
    h.get_by_label(Command::Export.label()).click();
    h.run();
    assert_eq!(h.state().2.capturing, Some(Command::Export));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run();
    let wanted = KeyCombo::new(true, false, egui::Key::K);
    assert_eq!(h.state().1.combo(Command::Export), wanted);
    assert!(h.state().3, "the change is reported so the app saves it");
    h.get_by_label("Reset").click();
    h.run();
    assert_eq!(h.state().1, crate::state::Keymap::default());
}

#[test]
fn the_shortcuts_window_refuses_a_taken_key() {
    use crate::state::Command;
    let mut h = shortcuts();
    h.run();
    h.get_by_label(Command::Export.label()).click();
    h.run();
    let open = Command::Open.default_combo();
    h.key_press_modifiers(open.modifiers(), open.key);
    h.run();
    assert_eq!(h.state().1, crate::state::Keymap::default());
    let message = h.state().2.message.clone().expect("a refusal is shown");
    h.get_by_label(&message);
    assert!(h.query_by_label("Reset all keys").is_some());
}

#[test]
fn sliders_grow_with_the_panel() {
    let width = |panel: f32| {
        let mut h = develop_at(Some(EditorState::new(5200.0, 4.0)), panel);
        h.run();
        let slider = h
            .get_all_by_role_and_label(Role::Slider, "Exposure")
            .next()
            .expect("slider");
        slider.rect().width()
    };
    let (narrow, wide) = (width(360.0), width(700.0));
    assert!(wide > narrow + 200.0, "{narrow} -> {wide}");
}

#[test]
fn the_panels_menu_hides_panels_one_by_one_and_all_at_once() {
    use crate::state::PanelLayout;
    let mut h = Harness::builder().with_size([400.0, 300.0]).build_ui_state(
        |ui, (layout, changed): &mut (PanelLayout, bool)| {
            *changed |= panels_menu(ui, layout);
        },
        (PanelLayout::default(), false),
    );
    h.run();
    h.get_by_label("Panels").click();
    h.run();
    h.get_by_label("Filmstrip").click();
    h.run();
    assert!(!h.state().0.filmstrip && h.state().0.left);
    assert!(h.state().1);
    h.get_by_label("Panels").click();
    h.run();
    h.get_by_label("Show all panels (Shift+Tab)").click();
    h.run();
    assert!(h.state().0.all_shown());
    h.get_by_label("Panels").click();
    h.run();
    h.get_by_label("Hide all panels (Shift+Tab)").click();
    h.run();
    assert_eq!(
        h.state().0,
        PanelLayout {
            left: false,
            right: false,
            filmstrip: false
        }
    );
}
