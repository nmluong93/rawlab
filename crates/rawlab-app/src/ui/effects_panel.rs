//! The Effects section of the Develop panel: post-crop vignetting and grain.

use crate::state::{EditorState, Slider};

use super::slider_row::slider_row;

/// Draw the Effects section.
pub fn effects_section(ui: &mut egui::Ui, st: &mut EditorState) {
    egui::CollapsingHeader::new("Effects")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Post-Crop Vignetting");
                if ui.small_button("Reset").clicked() {
                    st.reset_effects();
                }
            });
            for s in Slider::VIGNETTE {
                slider_row(ui, st, s);
            }
            ui.label("Grain");
            for s in Slider::GRAIN {
                slider_row(ui, st, s);
            }
            ui.small("Zoom to 1:1 (Z) to judge grain.");
        });
}
