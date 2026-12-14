//! The keyboard shortcuts window.

use crate::state::{SHORTCUTS, shortcut_areas};

pub fn shortcuts_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("Keyboard shortcuts")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            for area in shortcut_areas() {
                ui.strong(area);
                egui::Grid::new(area).num_columns(2).striped(true).show(ui, |ui| {
                    for sc in SHORTCUTS.iter().filter(|s| s.area == area) {
                        ui.monospace(sc.keys);
                        ui.label(sc.action);
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
            }
        });
}
