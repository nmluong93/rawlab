//! The window's toolbar (library menu, module switch, import, export, background work) and
//! status bar.

use super::RawlabApp;
use crate::state::{Command, Module, count_label};
use crate::ui::{library_menu, panels_menu};

impl RawlabApp {
    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Hover texts name the user's keys, which they may have changed.
        let keys = &self.settings.shortcuts;
        let grid_hint = keys.hint("Browse the catalog", Command::Grid);
        let develop_hint = keys.hint("Edit the open photo", Command::Develop);
        let import_hint = keys.hint("Add RAW files to the catalog", Command::Import);
        let export_hint = keys.hint(
            "Export the open photo, or the selected photos in the Library",
            Command::Export,
        );
        ui.horizontal(|ui| {
            let busy = self.importing.is_some() || self.copying.is_some();
            let can_save_metadata = self.can_save_metadata();
            if let Some(choice) = library_menu(
                ui,
                self.library_folder.as_deref(),
                &self.settings.recent,
                busy,
                self.settings.backup,
                can_save_metadata,
            ) {
                self.library_choice(choice);
            }
            if self.gate.is_some() {
                return;
            }
            ui.separator();
            if ui
                .selectable_label(self.module == Module::Library, "Library")
                .on_hover_text(grid_hint)
                .clicked()
            {
                self.show_library(ctx);
            }
            let develop = ui.add_enabled(
                self.photo.is_some(),
                egui::Button::selectable(self.module == Module::Develop, "Develop"),
            );
            if develop.on_hover_text(develop_hint).clicked() {
                self.show_develop();
            }
            ui.separator();
            let can_import = self.importing.is_none() && self.copying.is_none();
            if ui
                .add_enabled(can_import, egui::Button::new("Import..."))
                .on_hover_text("Copy photos from a camera card into the library, or add them in place")
                .clicked()
            {
                self.open_import_window(ctx);
            }
            if ui
                .add_enabled(can_import, egui::Button::new("Import photos..."))
                .on_hover_text(import_hint)
                .clicked()
            {
                self.pick_and_import(false, ctx);
            }
            if ui
                .add_enabled(can_import, egui::Button::new("Import folder..."))
                .on_hover_text("Add every RAW file in a folder and its subfolders")
                .clicked()
            {
                self.pick_and_import(true, ctx);
            }
            if ui
                .add_enabled(can_import, egui::Button::new("Import Lightroom catalog..."))
                .on_hover_text(
                    "Add the photos of a Lightroom Classic catalog with their edits, ratings, flags \
                     and color labels. The catalog is only read.",
                )
                .clicked()
            {
                self.pick_lightroom_catalog(ctx);
            }
            if self.tether.is_some() {
                if ui
                    .button("Stop tethering")
                    .on_hover_text("Stop watching the folder for new shots")
                    .clicked()
                {
                    self.stop_tether();
                }
            } else if ui
                .add_enabled(can_import, egui::Button::new("Tether..."))
                .on_hover_text(
                    "Watch the folder your camera's tethering app saves into (Sony Imaging Edge \
                     Remote, for example). Each new shot is added and opened.",
                )
                .clicked()
            {
                self.pick_tether_folder();
            }
            let to_export = self.export_sources().len();
            let label = match (self.module, to_export) {
                (Module::Library, n) if n > 1 => format!("Export {n} photos..."),
                _ => "Export...".to_string(),
            };
            if ui
                .add_enabled(to_export > 0, egui::Button::new(label))
                .on_hover_text(export_hint)
                .clicked()
            {
                self.export_dialog = true;
            }
            // A change is saved at the end of the frame (`ui` in shell.rs).
            panels_menu(ui, &mut self.settings.panels);
            if ui
                .button("?")
                .on_hover_text("Keyboard shortcuts (Cmd+/)")
                .clicked()
            {
                self.show_shortcuts = true;
            }
            if self.module == Module::Library {
                let n = self.library.selection().len();
                let can_sync = self.copied.is_some() && n > 0 && self.syncing.is_none();
                if ui
                    .add_enabled(can_sync, egui::Button::new(format!("Sync settings ({n})")))
                    .on_hover_text("Paste the copied settings onto the selected photos (Cmd+Shift+V)")
                    .clicked()
                {
                    self.sync_selection(ctx);
                }
            }
            self.copy_progress(ui);
            for b in [&self.importing, &self.opening, &self.exporting, &self.syncing]
                .into_iter()
                .flatten()
            {
                ui.spinner();
                ui.label(b);
            }
        });
    }

    pub(super) fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(&self.status);
            if self.gate.is_some() {
                return;
            }
            if self.module == Module::Library {
                ui.separator();
                ui.label(count_label(self.library.photos().len(), self.library.total()));
                return;
            }
            if !self.panel.technical {
                return;
            }
            if let Some(d) = *self.last_render.lock().expect("timing lock") {
                ui.separator();
                ui.label(format!("render {:.1} ms", d.as_secs_f64() * 1000.0));
            }
            if let Some(p) = &self.photo {
                ui.separator();
                ui.label(format!(
                    "GPU image {} MB · decode {} ms",
                    p.image.gpu_bytes() / 1_000_000,
                    p.decode_time.as_millis()
                ));
            }
        });
    }
}
