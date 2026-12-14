//! The Develop panel: white balance, tone, presence, tone curve, color mixer and lens
//! corrections.

use rawlab_core::PhotoLens;

use crate::state::{AutoTarget, CurveChannel, EditorState, HslChannel, Slider};

use super::curve_editor::curve_editor;
use super::lens_panel::lens_section;
use super::slider_row::slider_row;

/// Which tabs are open in the Develop panel, and a curve point being dragged.
pub struct PanelState {
    curve_channel: CurveChannel,
    hsl_channel: HslChannel,
    curve_drag: Option<usize>,
    /// Maker chosen in the lens profile picker.
    lens_maker: Option<String>,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            curve_channel: CurveChannel::Rgb,
            hsl_channel: HslChannel::Hue,
            curve_drag: None,
            lens_maker: None,
        }
    }
}

/// What the panel asks the shell to do after drawing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PanelResponse {
    /// The pointer reached a Texture, Clarity or Dehaze slider: build their guides now, so the
    /// first drag does not pay for them.
    pub prepare_guides: bool,
    /// The user asked for Auto (button, or Shift+double-click on a slider).
    pub auto: Option<AutoTarget>,
}

impl PanelState {
    /// Forget choices tied to the previous photo.
    pub fn photo_changed(&mut self) {
        self.lens_maker = None;
    }
}

pub fn develop_panel(
    ui: &mut egui::Ui,
    photo: Option<(&mut EditorState, &PhotoLens)>,
    panel: &mut PanelState,
) -> PanelResponse {
    let mut response = PanelResponse::default();
    ui.heading("Develop");
    ui.add_space(4.0);
    let Some((st, lens)) = photo else {
        ui.label("No photo open.");
        return response;
    };

    ui.horizontal(|ui| {
        ui.label("White balance:");
        let label = if st.is_as_shot() { "As Shot" } else { "Custom" };
        if ui.selectable_label(st.is_as_shot(), label).clicked() {
            st.set_as_shot();
        }
        if ui
            .button("Auto")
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
                    .button("Auto")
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
        response.auto = response.auto.or(slider_row(ui, st, s).auto);
    }
    ui.separator();
    ui.label("Presence");
    for s in Slider::PRESENCE {
        let row = slider_row(ui, st, s);
        response.prepare_guides |= row.hovered && s.needs_guides();
        response.auto = response.auto.or(row.auto);
    }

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
            ui.label("Region");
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
    lens_section(ui, st, lens, &mut panel.lens_maker);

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
    ui.add_space(8.0);
    ui.collapsing("Edit recipe (JSON)", |ui| {
        ui.monospace(st.recipe().to_json());
    });
    response
}
