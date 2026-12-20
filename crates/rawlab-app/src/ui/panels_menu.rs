//! The Panels menu: show or hide the panels around the photo.

use crate::state::{PanelLayout, PanelSide};

/// Draw the menu. Returns true when the layout changed, so the app saves it.
pub fn panels_menu(ui: &mut egui::Ui, layout: &mut PanelLayout) -> bool {
    let mut changed = false;
    ui.menu_button("Panels", |ui| {
        for (side, name) in [
            (PanelSide::Left, "Left panel"),
            (PanelSide::Right, "Right panel"),
            (PanelSide::Filmstrip, "Filmstrip"),
        ] {
            let mut shown = layout.shown(side);
            if ui.checkbox(&mut shown, name).changed() {
                layout.toggle(side);
                changed = true;
            }
        }
        ui.separator();
        if ui.button("Hide or show side panels (Tab)").clicked() {
            layout.toggle_sides();
            changed = true;
        }
        let all = if layout.all_shown() {
            "Hide all panels (Shift+Tab)"
        } else {
            "Show all panels (Shift+Tab)"
        };
        if ui.button(all).clicked() {
            layout.toggle_all();
            changed = true;
        }
    });
    changed
}
