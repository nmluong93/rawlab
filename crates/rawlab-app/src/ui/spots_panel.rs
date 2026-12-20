//! The Spot Removal section of the Develop panel: open the tool, choose Heal or Clone, and set
//! the size, feather and opacity of the selected spot (and of new ones). Placing and moving
//! spots on the photo is in `app/spots.rs`.

use rawlab_core::recipe::{SpotMode, spot_limits};

use crate::state::{EditorState, MaskTool, SpotTool};

/// One labelled slider (its value shown in `unit`s of the stored value); returns the new
/// stored value and whether it starts an edit.
fn value_row(ui: &mut egui::Ui, label: &str, v: f32, range: (f32, f32), unit: f32) -> Option<(f32, bool)> {
    let mut out = None;
    ui.horizontal(|ui| {
        super::slider_row::fit_slider(ui);
        let l = ui.add_sized([crate::state::SLIDER_LABEL_WIDTH, 18.0], egui::Label::new(label));
        let mut x = v * unit;
        let r = ui
            .add(egui::Slider::new(&mut x, range.0 * unit..=range.1 * unit).fixed_decimals(1))
            .labelled_by(l.id);
        if r.changed() {
            out = Some((x / unit, r.drag_started() || !r.dragged()));
        }
    });
    out
}

/// Draw the section.
pub fn spots_section(ui: &mut egui::Ui, st: &mut EditorState, tool: &mut SpotTool, masks: &mut MaskTool) {
    egui::CollapsingHeader::new("Spot Removal")
        .default_open(false)
        .show(ui, |ui| {
            if ui
                .checkbox(&mut tool.active, "Remove spots on the photo (Q)")
                .changed()
                && tool.active
            {
                masks.active = false;
            }
            let mut spots = st.recipe().spots.clone();
            tool.fit(spots.len());
            if tool.active {
                ui.small("Click a spot to cover it; drag a circle to move it or its source.");
            }
            let selected = tool.selected.filter(|&i| i < spots.len());
            ui.horizontal(|ui| {
                for (mode, text, tip) in [
                    (
                        SpotMode::Heal,
                        "Heal",
                        "Match the source to the spot's surroundings",
                    ),
                    (SpotMode::Clone, "Clone", "Copy the source as it is"),
                ] {
                    let current = selected.map_or(tool.mode, |i| spots[i].mode);
                    if ui
                        .add(egui::Button::selectable(current == mode, text))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        tool.mode = mode;
                        if let Some(i) = selected {
                            spots[i].mode = mode;
                            st.set_spots(spots.clone(), true);
                        }
                    }
                }
            });
            let (size, feather, opacity) = match selected {
                Some(i) => (spots[i].radius, spots[i].feather, spots[i].opacity),
                None => (tool.size, tool.feather, tool.opacity),
            };
            // The new size, feather and opacity, and whether the change starts an edit.
            let mut edit = None;
            if let Some((v, begin)) = value_row(ui, "Size", size, spot_limits::RADIUS, 100.0) {
                edit = Some(((v, feather, opacity), begin));
            }
            if let Some((v, begin)) = value_row(ui, "Feather", feather, spot_limits::FRACTION, 100.0) {
                edit = Some(((size, v, opacity), begin));
            }
            if let Some((v, begin)) = value_row(ui, "Opacity", opacity, spot_limits::FRACTION, 100.0) {
                edit = Some(((size, feather, v), begin));
            }
            if let Some(((r, f, o), begin)) = edit {
                (tool.size, tool.feather, tool.opacity) = (r, f, o);
                if let Some(i) = selected {
                    let s = &mut spots[i];
                    (s.radius, s.feather, s.opacity) = (r, f, o);
                    *s = s.clamped();
                    st.set_spots(spots.clone(), begin);
                }
            }
            ui.horizontal(|ui| {
                ui.label(match spots.len() {
                    0 => "No spots".to_string(),
                    1 => "1 spot".to_string(),
                    n => format!("{n} spots"),
                });
                if ui
                    .add_enabled(selected.is_some(), egui::Button::new("Delete spot"))
                    .on_hover_text("Remove the selected spot (Delete)")
                    .clicked()
                    && let Some(i) = selected
                {
                    spots.remove(i);
                    tool.fit(spots.len());
                    st.set_spots(spots.clone(), true);
                }
                if ui
                    .add_enabled(!spots.is_empty(), egui::Button::new("Clear all"))
                    .clicked()
                {
                    tool.selected = None;
                    st.set_spots(Vec::new(), true);
                }
            });
        });
}
