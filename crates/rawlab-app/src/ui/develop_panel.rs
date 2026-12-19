//! The Develop panel: white balance, tone, presence, tone curve, color mixer, color grading,
//! detail, lens corrections, effects and calibration.

use rawlab_core::PhotoLens;
use rawlab_core::develop::WbPreset;
use rawlab_core::recipe::CURRENT_PROCESS_VERSION;

use crate::state::{
    AutoTarget, CropTool, CurveChannel, EditorState, GradeRange, HslChannel, MaskTool, Slider, SpotTool,
    missing_profile_note, profile_choices, wb_label, wb_step_label,
};

use super::calibration_panel::calibration_section;
use super::crop_panel::crop_section;
use super::curve_editor::curve_editor;
use super::effects_panel::effects_section;
use super::grading_panel::grading_section;
use super::lens_panel::lens_section;
use super::masks_panel::masks_section;
use super::slider_row::slider_row;
use super::spots_panel::spots_section;

/// Which tabs are open in the Develop panel, and a curve point being dragged.
pub struct PanelState {
    curve_channel: CurveChannel,
    hsl_channel: HslChannel,
    grade_range: GradeRange,
    curve_drag: Option<usize>,
    /// Maker chosen in the lens profile picker.
    lens_maker: Option<String>,
    /// The Crop & Straighten tool.
    pub crop: CropTool,
    /// Show technical details (render time, GPU memory, the recipe as JSON).
    pub technical: bool,
    /// The white balance eyedropper is waiting for a click on the photo.
    pub picking_wb: bool,
    /// The Masks tool.
    pub masks: MaskTool,
    /// The Spot Removal tool.
    pub spots: SpotTool,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            curve_channel: CurveChannel::Rgb,
            hsl_channel: HslChannel::Hue,
            grade_range: GradeRange::Shadows,
            curve_drag: None,
            lens_maker: None,
            crop: CropTool::default(),
            technical: false,
            picking_wb: false,
            masks: MaskTool::default(),
            spots: SpotTool::default(),
        }
    }
}

/// What the panel asks the shell to do after drawing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PanelResponse {
    /// The pointer reached a Texture, Clarity or Dehaze slider: build their guides now, so the
    /// first drag does not pay for them.
    pub prepare_guides: bool,
    /// Auto straighten was pressed.
    pub auto_straighten: bool,
    /// The user asked for Auto (button, or Shift+double-click on a slider).
    pub auto: Option<AutoTarget>,
    /// Import Profile was pressed: pick a DCP file to add to the library.
    pub import_profile: bool,
}

impl PanelState {
    /// Forget choices tied to the previous photo.
    pub fn photo_changed(&mut self) {
        self.lens_maker = None;
        self.crop.close();
        self.picking_wb = false;
        self.masks.photo_changed();
        self.spots.photo_changed();
    }
}

/// The open photo as the Develop panel sees it.
pub struct PanelPhoto<'a> {
    pub editor: &'a mut EditorState,
    pub lens: &'a PhotoLens,
    /// Size of the upright, uncropped photo.
    pub display: (u32, u32),
    /// The user's DCP profiles for the photo's camera.
    pub dcp_names: &'a [String],
}

/// The camera color profile picker. `dcp_names` are the user's DCP profiles for this camera.
/// Returns true when Import Profile was pressed.
fn profile_row(ui: &mut egui::Ui, st: &mut EditorState, dcp_names: &[String]) -> bool {
    let mut import = false;
    ui.horizontal(|ui| {
        ui.label("Profile:");
        let current = st.recipe().profile.clone();
        let _ = egui::ComboBox::from_id_salt("camera profile")
            .selected_text(current.label())
            .show_ui(ui, |ui| {
                for p in profile_choices(dcp_names) {
                    if ui.selectable_label(current == p, p.label()).clicked() {
                        st.set_profile(p);
                    }
                }
            })
            .response
            .on_hover_text("The starting look of the photo's color and contrast")
            .accessible_name("Camera profile");
        import = ui
            .small_button("Import...")
            .on_hover_text("Add a DCP camera profile file to this library")
            .clicked();
    });
    if let Some(note) = missing_profile_note(&st.recipe().profile, dcp_names) {
        ui.colored_label(ui.visuals().warn_fg_color, note);
    }
    import
}

pub fn develop_panel(
    ui: &mut egui::Ui,
    photo: Option<PanelPhoto<'_>>,
    panel: &mut PanelState,
) -> PanelResponse {
    let mut response = PanelResponse::default();
    ui.heading("Develop");
    ui.add_space(4.0);
    let Some(PanelPhoto {
        editor: st,
        lens,
        display,
        dcp_names,
    }) = photo
    else {
        ui.label("No photo open.");
        return response;
    };
    response.auto_straighten = crop_section(ui, st, &mut panel.crop, display);
    spots_section(ui, st, &mut panel.spots, &mut panel.masks);
    let masks_were_on = panel.masks.active;
    masks_section(ui, st, &mut panel.masks);
    if panel.masks.active && !masks_were_on {
        // One tool on the photo at a time.
        panel.spots.active = false;
    }
    ui.separator();
    process_version_notice(ui, st);

    egui::CollapsingHeader::new("Basic")
        .default_open(true)
        .show(ui, |ui| {
            response.import_profile = profile_row(ui, st, dcp_names);
            ui.horizontal(|ui| {
                ui.label("WB:");
                let current = st.recipe().white_balance;
                let _ = egui::ComboBox::from_id_salt("wb preset")
                    .selected_text(wb_label(&current))
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(st.is_as_shot(), "As Shot").clicked() {
                            st.set_as_shot();
                        }
                        for p in WbPreset::ALL {
                            if ui
                                .selectable_label(WbPreset::of(&current) == Some(p), p.label())
                                .clicked()
                            {
                                st.set_white_balance(p.white_balance(), &wb_step_label(p.label()));
                            }
                        }
                    })
                    .response
                    .accessible_name("White balance");
                if ui
                    .selectable_label(panel.picking_wb, "🖊")
                    .on_hover_text("White balance eyedropper (W): click something neutral grey")
                    .clicked()
                {
                    panel.picking_wb = !panel.picking_wb;
                }
                if ui
                    .small_button("Reset")
                    .on_hover_text("Reset white balance and tone")
                    .clicked()
                {
                    st.reset_group(&Slider::BASIC);
                }
                if ui
                    .small_button("Auto")
                    .on_hover_text("Neutralize the light from the photo itself (Cmd+Shift+U)")
                    .clicked()
                {
                    response.auto = Some(AutoTarget::WhiteBalance);
                }
            });
            for s in Slider::BASIC {
                if s == Slider::Exposure {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Tone");
                        if ui
                            .small_button("Auto")
                            .on_hover_text(
                                "Set exposure, tone and color from the photo (Cmd+U). \
                                 Shift+double-click a slider for just that one.",
                            )
                            .clicked()
                        {
                            response.auto = Some(AutoTarget::Tone);
                        }
                    });
                }
                let row = slider_row(ui, st, s);
                response.prepare_guides |= row.hovered && s.needs_guides(st.recipe().process());
                response.auto = response.auto.or(row.auto);
            }
        });
    egui::CollapsingHeader::new("Presence")
        .default_open(true)
        .show(ui, |ui| {
            if ui.small_button("Reset").clicked() {
                st.reset_group(&Slider::PRESENCE);
            }
            for s in Slider::PRESENCE {
                let row = slider_row(ui, st, s);
                response.prepare_guides |= row.hovered && s.needs_guides(st.recipe().process());
                response.auto = response.auto.or(row.auto);
            }
        });
    ui.separator();
    egui::CollapsingHeader::new("Tone Curve")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for ch in CurveChannel::ALL {
                    if ui
                        .selectable_label(panel.curve_channel == ch, ch.label())
                        .clicked()
                    {
                        panel.curve_channel = ch;
                        panel.curve_drag = None;
                    }
                }
                if ui.small_button("Reset").clicked() {
                    st.reset_curve(panel.curve_channel);
                }
            });
            curve_editor(ui, st, panel.curve_channel, &mut panel.curve_drag);
            ui.small("Click to add a point, drag to move it, double-click to remove it.");
            ui.horizontal(|ui| {
                ui.label("Region");
                if ui.small_button("Reset").clicked() {
                    st.reset_group(&Slider::CURVE_REGIONS);
                }
            });
            for s in Slider::CURVE_REGIONS {
                slider_row(ui, st, s);
            }
            egui::CollapsingHeader::new("Split points").show(ui, |ui| {
                for s in Slider::CURVE_SPLITS {
                    slider_row(ui, st, s);
                }
            });
        });

    egui::CollapsingHeader::new("Color Mixer")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for ch in HslChannel::ALL {
                    if ui.selectable_label(panel.hsl_channel == ch, ch.label()).clicked() {
                        panel.hsl_channel = ch;
                    }
                }
                if ui.small_button("Reset").clicked() {
                    st.reset_hsl();
                }
            });
            for s in Slider::hsl(panel.hsl_channel) {
                slider_row(ui, st, s);
            }
        });
    grading_section(ui, st, &mut panel.grade_range);
    egui::CollapsingHeader::new("Detail")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Sharpening");
                if ui.small_button("Reset").clicked() {
                    st.reset_detail();
                }
            });
            for s in Slider::SHARPENING {
                slider_row(ui, st, s);
            }
            ui.label("Noise Reduction");
            for s in Slider::NOISE_REDUCTION {
                slider_row(ui, st, s);
            }
            ui.small("Zoom to 1:1 (Z) to judge sharpening and noise.");
        });
    lens_section(ui, st, lens, &mut panel.lens_maker);
    effects_section(ui, st);
    calibration_section(ui, st);

    ui.separator();
    ui.horizontal(|ui| {
        if ui.add_enabled(st.can_undo(), egui::Button::new("Undo")).clicked() {
            st.undo();
        }
        if ui.add_enabled(st.can_redo(), egui::Button::new("Redo")).clicked() {
            st.redo();
        }
        if ui.button("Reset all").clicked() {
            st.reset_all();
        }
    });
    if panel.technical {
        ui.add_space(8.0);
        ui.collapsing("Edit recipe (JSON)", |ui| {
            ui.monospace(st.recipe().to_json());
        });
    }
    response
}

/// Offer to move a recipe made with older develop math to the current process version.
fn process_version_notice(ui: &mut egui::Ui, st: &mut EditorState) {
    if !st.has_old_process() {
        return;
    }
    ui.label(st.process_update_note());
    if ui
        .button(format!("Update to process version {CURRENT_PROCESS_VERSION}"))
        .on_hover_text("Keeps your settings; the shadows and the brightest tones may look different")
        .clicked()
    {
        st.update_process_version();
    }
    ui.separator();
}
