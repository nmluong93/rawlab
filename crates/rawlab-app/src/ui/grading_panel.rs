//! The Color Grading section of the Develop panel: one wheel at a time (Shadows, Midtones,
//! Highlights, Global) as Hue, Saturation and Luminance sliders, then Blending and Balance.

use crate::state::{EditorState, GradeRange, Slider};

use super::slider_row::slider_row;

/// Draw the Color Grading section. `range` is the wheel being shown.
pub fn grading_section(ui: &mut egui::Ui, st: &mut EditorState, range: &mut GradeRange) {
    egui::CollapsingHeader::new("Color Grading")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for r in GradeRange::ALL {
                    if ui.selectable_label(*range == r, r.label()).clicked() {
                        *range = r;
                    }
                }
                if ui.small_button("Reset").clicked() {
                    st.reset_color_grading();
                }
            });
            for s in Slider::grade(*range) {
                slider_row(ui, st, s);
            }
            ui.separator();
            slider_row(ui, st, Slider::GradeBlending);
            slider_row(ui, st, Slider::GradeBalance);
        });
}
