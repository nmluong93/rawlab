//! The Crop & Straighten section of the Develop panel.

use crate::state::{Aspect, CropTool, EditorState, apply_aspect, is_widget_snap, set_angle};

/// Fine step of the Angle slider, in degrees.
const ANGLE_STEP: f32 = 0.01;

/// Draw the section. Returns true when the user asked for Auto straighten.
pub fn crop_section(
    ui: &mut egui::Ui,
    st: &mut EditorState,
    tool: &mut CropTool,
    display: (u32, u32),
) -> bool {
    let mut auto = false;
    egui::CollapsingHeader::new("Crop & Straighten")
        .default_open(false)
        .show(ui, |ui| {
            let crop = st.recipe().crop;
            ui.horizontal(|ui| {
                if tool.active {
                    if ui.button("Done").on_hover_text("Apply the crop (Enter or R)").clicked() {
                        tool.close();
                    }
                    if ui.button("Cancel").on_hover_text("Go back to the crop before (Esc)").clicked() {
                        st.set_crop(tool.original, true);
                        tool.close();
                    }
                } else if ui.button("Edit crop").on_hover_text("Open the crop overlay (R)").clicked() {
                    tool.open(crop);
                }
                if ui.small_button("Reset").clicked() {
                    st.set_crop(rawlab_core::Crop::default(), true);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Aspect:");
                let before = tool.aspect;
                let _ = egui::ComboBox::from_id_salt("crop aspect")
                    .selected_text(tool.aspect.label())
                    .show_ui(ui, |ui| {
                        for a in Aspect::ALL {
                            ui.selectable_value(&mut tool.aspect, a, a.label());
                        }
                    })
            .response
            .accessible_name("Aspect");
                let flipped = ui
                    .toggle_value(&mut tool.portrait, "Portrait")
                    .on_hover_text("Swap width and height of the ratio (X)")
                    .changed();
                if before != tool.aspect || flipped {
                    let a = tool.aspect.ratio(display, tool.portrait);
                    st.set_crop(apply_aspect(&crop, a, display), true);
                }
            });
            ui.horizontal(|ui| {
                ui.add_sized([80.0, 18.0], egui::Label::new("Angle"));
                let mut angle = crop.angle;
                let (lo, hi) = rawlab_core::recipe::limits::ANGLE;
                let r = ui.add(egui::Slider::new(&mut angle, lo..=hi).step_by(ANGLE_STEP as f64).fixed_decimals(2).suffix("°"));
                // Auto straighten leaves angles off the slider's grid; snapping one is no edit.
                if r.changed() && !is_widget_snap(crop.angle, angle, ANGLE_STEP, (lo, hi)) {
                    let a = tool.aspect.ratio(display, tool.portrait);
                    st.set_crop(set_angle(&crop, angle, a, display), r.drag_started() || !r.dragged());
                }
                if r.double_clicked() {
                    let a = tool.aspect.ratio(display, tool.portrait);
                    st.set_crop(set_angle(&crop, 0.0, a, display), true);
                }
                auto = ui
                    .button("Auto")
                    .on_hover_text("Level the horizon or verticals automatically")
                    .clicked();
            });
            ui.small("Drag edges or corners to crop, drag inside to move. Cmd+drag a line along the horizon to level it.");
        });
    auto
}
