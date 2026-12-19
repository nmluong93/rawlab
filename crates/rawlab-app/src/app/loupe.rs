//! The Library loupe: one photo large, and E to switch between it and the grid.

use super::RawlabApp;
use crate::state::Module;
use crate::ui::{LibraryAction, loupe_bar, loupe_keys};

impl RawlabApp {
    /// E: the loupe of the selected photo (or the photo open in Develop), or back to the grid
    /// when the loupe is up.
    pub(super) fn toggle_loupe(&mut self, ctx: &egui::Context) {
        if self.module == Module::Library && self.loupe.open {
            self.loupe.open = false;
            return;
        }
        self.show_library(ctx);
        self.loupe.open = self.library.selected().is_some();
    }

    /// The loupe: the selected photo large, opened like a Develop photo so its edits show,
    /// it zooms to 1:1 and its neighbours are decoded ahead.
    pub(super) fn loupe_view(&mut self, ui: &mut egui::Ui) -> Option<LibraryAction> {
        let selected = self.library.selected();
        let open = self.photo.as_ref().and_then(|p| p.id);
        if let Some(id) = self.loupe.photo_to_open(selected, open, self.opening_id) {
            let ctx = ui.ctx().clone();
            self.load_photo(id, &ctx);
        }
        let photo = selected.and_then(|id| self.library.photo(id)).cloned();
        let mut action = loupe_bar(ui, &mut self.loupe, photo.as_ref());
        ui.separator();
        let keys = self.confirm_remove.is_none();
        if keys && let Some(a) = loupe_keys(ui, &self.library) {
            action = Some(a);
        }
        let showing = selected.is_some() && (selected == open || selected == self.opening_id);
        if showing {
            self.photo_view(ui);
        } else {
            let text = match selected {
                None => "Select a photo to see it here.",
                Some(_) => "This photo cannot be shown. The status bar says why.",
            };
            ui.centered_and_justified(|ui| ui.label(text));
        }
        action
    }
}
