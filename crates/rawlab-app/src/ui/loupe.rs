//! The Library loupe's bar and keys. The photo itself is drawn by the app's photo view.

use rawlab_core::CatalogPhoto;

use super::LibraryAction;
use super::library_filter::label_color;
use crate::state::{LibraryState, Loupe, stars};

/// The bar above the loupe photo: its name and marks, the auto-advance switch, and the way
/// back to the grid.
pub fn loupe_bar(
    ui: &mut egui::Ui,
    loupe: &mut Loupe,
    photo: Option<&CatalogPhoto>,
) -> Option<LibraryAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        if ui
            .button("Grid")
            .on_hover_text("Back to the grid (G, E or Esc)")
            .clicked()
        {
            action = Some(LibraryAction::Grid);
        }
        ui.separator();
        if let Some(p) = photo {
            ui.label(egui::RichText::new(p.display_name()).strong());
            ui.label(egui::RichText::new(stars(p.rating)).color(egui::Color32::from_rgb(240, 200, 80)));
            if let Some(color) = label_color(p.label) {
                ui.colored_label(color, p.label.name());
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.checkbox(&mut loupe.auto_advance, "Auto advance")
                .on_hover_text(
                    "Move to the next photo after each rating, flag or label key, in the grid, the loupe and Develop \
                 (Shift+P / X / U does it once)",
                );
        });
    });
    action
}

/// Keys that only the loupe has: Left and Right move through the photos, Enter opens the
/// photo in Develop, Esc goes back to the grid. Up and Down are left to the photo view.
pub fn loupe_keys(ui: &egui::Ui, library: &LibraryState) -> Option<LibraryAction> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    let selected = library.selected();
    let (left, right, enter, esc) = ui.input_mut(|i| {
        use egui::{Key, Modifiers};
        (
            i.consume_key(Modifiers::NONE, Key::ArrowLeft),
            i.consume_key(Modifiers::NONE, Key::ArrowRight),
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Escape),
        )
    });
    if esc {
        return Some(LibraryAction::Grid);
    }
    if enter {
        return selected.map(LibraryAction::Open);
    }
    let step = match (left, right) {
        (true, false) => -1,
        (false, true) => 1,
        _ => return None,
    };
    library.neighbor(selected, step).map(LibraryAction::Select)
}
