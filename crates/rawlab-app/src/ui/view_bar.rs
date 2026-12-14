//! The bar above the photo: zoom level, Before/After and the clipping overlay.

use crate::state::{ViewState, Zoom};

pub fn view_bar(ui: &mut egui::Ui, view: &mut ViewState) {
    ui.horizontal(|ui| {
        ui.label("Zoom:");
        for z in Zoom::LEVELS {
            if ui.selectable_label(view.zoom == z, z.label()).clicked() {
                view.set_zoom(z);
            }
        }
        ui.separator();
        ui.toggle_value(&mut view.before, "Before")
            .on_hover_text("Show the photo without edits (\\)");
        ui.toggle_value(&mut view.clipping, "Clipping")
            .on_hover_text("Show clipped highlights in red and shadows in blue (J)");
        ui.weak("Z: Fit / 1:1 · click to zoom · drag to move");
    });
}
