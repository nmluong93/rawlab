//! The Calibration section of the Develop panel: the shadows tint and the hue and saturation
//! of the red, green and blue primaries.

use crate::state::{EditorState, Slider};

use super::slider_row::slider_row;

/// Draw the Calibration section.
pub fn calibration_section(ui: &mut egui::Ui, st: &mut EditorState) {
    egui::CollapsingHeader::new("Calibration")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Shadows");
                if ui.small_button("Reset").clicked() {
                    st.reset_calibration();
                }
            });
            let [tint, primaries @ ..] = Slider::CALIBRATION;
            slider_row(ui, st, tint);
            for (name, pair) in ["Red Primary", "Green Primary", "Blue Primary"]
                .into_iter()
                .zip(primaries.chunks(2))
            {
                ui.label(name);
                for &s in pair {
                    slider_row(ui, st, s);
                }
            }
        });
}
