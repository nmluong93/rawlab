//! The Library module and the catalog behind it: import, the thumbnail grid, opening a photo
//! with its saved edits, and removing photos.

use std::path::{Path, PathBuf};

use rawlab_core::catalog::{ImportReport, collect_raw_files, import_files_while};
use rawlab_core::{Catalog, EditRecipe, PhotoId};

use super::{RawlabApp, file_name};
use crate::jobs::{Job, OpenRequest};
use crate::state::{Module, import_status, open_dialog_extensions};
use crate::ui::{
    GridOutput, InfoAction, LibraryAction, confirm_remove, filmstrip, filter_bar, library_grid, loupe_bar,
    loupe_keys, photo_info,
};

impl RawlabApp {
    pub(super) fn refresh_library(&mut self) {
        let Some(catalog) = &self.catalog else { return };
        match catalog.photos() {
            Ok(photos) => self.library.set_photos(photos, Path::exists),
            Err(e) => self.status = format!("Could not read the catalog: {e}"),
        }
    }

    /// Cmd+O: import one file and open it, as opening a file in Lightroom imports it.
    pub(super) fn pick_and_open(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("RAW", &open_dialog_extensions())
            .pick_file()
        {
            self.import(vec![path], true, ctx);
        }
    }

    pub(super) fn pick_and_import(&mut self, folder: bool, ctx: &egui::Context) {
        let picked = if folder {
            rfd::FileDialog::new().pick_folder().map(|f| vec![f])
        } else {
            rfd::FileDialog::new()
                .add_filter("RAW", &open_dialog_extensions())
                .pick_files()
        };
        if let Some(paths) = picked.filter(|p| !p.is_empty()) {
            self.import(paths, false, ctx);
        }
    }

    /// Add files or folders to the catalog in the background. `open_first` opens the first
    /// photo in Develop afterwards.
    pub(super) fn import(&mut self, inputs: Vec<PathBuf>, open_first: bool, ctx: &egui::Context) {
        let (Some(catalog_path), true) = (self.catalog_path.clone(), self.catalog.is_some()) else {
            // No catalog: a photo can still be opened, its edits just are not kept.
            if open_first && let Some(path) = inputs.into_iter().next() {
                let recipe = EditRecipe::default();
                self.open(
                    OpenRequest {
                        path,
                        id: None,
                        recipe,
                        history: None,
                    },
                    ctx,
                );
            }
            return;
        };
        if self.importing.is_some() {
            // One import at a time; this one starts when the running one finishes.
            self.queued_imports.push_back((inputs, open_first));
            self.status = "Waiting for the running import to finish...".into();
            return;
        }
        self.importing = Some("Importing...".into());
        let released = self.lock.released.clone();
        self.jobs.spawn(ctx, move || {
            // The worker uses its own connection; the catalog's WAL mode lets the UI keep reading.
            let result = Catalog::open(&catalog_path)
                .map_err(|e| e.to_string())
                .map(|mut catalog| {
                    let decoder = rawlab_core::decode::default_decoder();
                    let files = collect_raw_files(&inputs, decoder.extensions());
                    // Stop writing if another computer takes the library over meanwhile.
                    let keep_going = || !released.load(std::sync::atomic::Ordering::SeqCst);
                    import_files_while(&mut catalog, &files, decoder.as_ref(), keep_going)
                });
            Job::Imported { open_first, result }
        });
    }

    pub(super) fn import_finished(
        &mut self,
        open_first: bool,
        result: Result<ImportReport, String>,
        ctx: &egui::Context,
    ) {
        self.show_import_result(open_first, result, ctx);
        // The next queued import starts after this one's result is shown.
        if let Some((inputs, open)) = self.queued_imports.pop_front() {
            self.import(inputs, open, ctx);
        }
    }

    fn show_import_result(
        &mut self,
        open_first: bool,
        result: Result<ImportReport, String>,
        ctx: &egui::Context,
    ) {
        if self.catalog.is_none() {
            // The library was closed or taken over meanwhile; its status says so.
            return;
        }
        let report = match result {
            Ok(report) => report,
            Err(e) => {
                self.status = format!("Import failed: {e}");
                return;
            }
        };
        self.refresh_library();
        self.status = if report.photos.is_empty() && report.failed.is_empty() {
            "No RAW files found to import.".into()
        } else {
            import_status(&report)
        };
        match report.photos.first() {
            Some(&first) if open_first => self.open_photo(first, ctx),
            // Stay in Develop when the import was started from there; the user is editing.
            first => {
                if self.module == Module::Library {
                    self.library.select(first.copied());
                }
            }
        }
    }

    /// Open a catalog photo in Develop with its saved edits.
    pub(super) fn open_photo(&mut self, id: PhotoId, ctx: &egui::Context) {
        // A photo the loupe asked for meanwhile no longer keeps this one out of Develop.
        self.loupe.forget_request();
        self.library.select(Some(id));
        if self.photo.as_ref().is_some_and(|p| p.id == Some(id)) {
            self.module = Module::Develop;
            return;
        }
        self.load_photo(id, ctx);
    }

    /// Decode a catalog photo with its saved edits; it opens in Develop, or in the loupe when
    /// the loupe asked for it.
    fn load_photo(&mut self, id: PhotoId, ctx: &egui::Context) {
        let (Some(catalog), Some(photo)) = (&self.catalog, self.library.photo(id)) else {
            return;
        };
        let path = photo.path.clone();
        if !path.exists() {
            self.status = format!(
                "The original of {} is missing: {}",
                photo.file_name,
                path.display()
            );
            return;
        }
        // A recipe that cannot be read (made by a newer rawlab) is never opened, so it is never
        // saved over.
        let saved = match self.pending_recipe(id) {
            Some(recipe) => Ok(recipe),
            None => catalog.recipe(id),
        };
        // A history that cannot be read only costs the undo steps: the photo opens without.
        let history = catalog.history(id).unwrap_or_else(|e| {
            log::warn!("history of {} not resumed: {e}", path.display());
            None
        });
        match saved {
            Ok(recipe) => self.open(
                OpenRequest {
                    path,
                    id: Some(id),
                    recipe,
                    history,
                },
                ctx,
            ),
            Err(e) => self.status = format!("Could not open {}: {e}", file_name(&path)),
        }
    }

    pub(super) fn show_library(&mut self, ctx: &egui::Context) {
        // The grid should show the edits just made: save them and refresh the thumbnail.
        if self.module == Module::Develop {
            self.close_photo(Some(ctx));
        }
        if let Some(id) = self.photo.as_ref().and_then(|p| p.id) {
            self.library.select(Some(id));
        }
        self.module = Module::Library;
        self.loupe.open = false;
        self.close_compare();
    }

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
    fn loupe_view(&mut self, ui: &mut egui::Ui) -> Option<LibraryAction> {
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

    pub(super) fn library_module(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let selected = self.library.selected().and_then(|id| self.library.photo(id));
        let missing = selected.is_some_and(|p| self.library.is_missing(p.id));
        let targets = self.library.mark_targets().len();
        let info = egui::Panel::right("info")
            .resizable(true)
            .default_size(260.0)
            .show(ui, |ui| {
                let input = self.keyword_input.for_photo(selected.map(|p| p.id));
                photo_info(ui, selected, missing, input, targets)
            })
            .inner;
        match info {
            Some(InfoAction::Mark(mark)) => {
                self.mark(mark);
            }
            Some(InfoAction::Keywords(edit)) => self.edit_keywords(edit),
            None => {}
        }
        if self.library.total() > 0 {
            let changed = egui::Panel::top("library filter")
                .show(ui, |ui| {
                    filter_bar(ui, self.library.filter(), self.library.keywords())
                })
                .inner;
            if let Some(f) = changed {
                self.library.set_filter(f);
            }
        }
        let mut output = None;
        if self.compare.open && !self.library.photos().is_empty() {
            let current = self.library.selected();
            let strip = egui::Panel::bottom("compare filmstrip")
                .show(ui, |ui| filmstrip(ui, &self.library, &mut self.thumbs, current))
                .inner;
            let mut action = strip.open.map(LibraryAction::Select);
            egui::CentralPanel::default().show(ui, |ui| {
                if let Some(a) = self.compare_view(ui) {
                    action = Some(a);
                }
            });
            output = Some(GridOutput {
                action,
                want_thumbs: strip.want_thumbs,
            });
        } else if self.loupe.open && !self.library.photos().is_empty() {
            let current = self.library.selected();
            let strip = egui::Panel::bottom("loupe filmstrip")
                .show(ui, |ui| filmstrip(ui, &self.library, &mut self.thumbs, current))
                .inner;
            let mut action = strip.open.map(LibraryAction::Select);
            egui::CentralPanel::default().show(ui, |ui| {
                if let Some(a) = self.loupe_view(ui) {
                    action = Some(a);
                }
            });
            output = Some(GridOutput {
                action,
                want_thumbs: strip.want_thumbs,
            });
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                if self.library.photos().is_empty() {
                    let text = if self.library.total() == 0 {
                        "The catalog is empty. Import photos or a folder to start (Cmd+Shift+I)."
                    } else {
                        "No photos match the filter."
                    };
                    ui.centered_and_justified(|ui| ui.label(text));
                    return;
                }
                // While the remove dialog is open, keys belong to it, not to the grid.
                let keys = self.confirm_remove.is_none();
                output = Some(library_grid(ui, &self.library, &mut self.thumbs, keys));
            });
        }
        if let Some(out) = output {
            self.load_thumbnails(&out.want_thumbs, ctx);
            match out.action {
                Some(LibraryAction::Select(id)) => self.library.select(Some(id)),
                Some(LibraryAction::Toggle(id)) => self.library.toggle(id),
                Some(LibraryAction::Extend(id)) => self.library.extend_to(id),
                Some(LibraryAction::SelectAll) => self.library.select_all(),
                Some(LibraryAction::Open(id)) => self.open_photo(id, ctx),
                Some(LibraryAction::Loupe(id)) => {
                    self.library.select(Some(id));
                    self.close_compare();
                    self.loupe.open = true;
                }
                Some(LibraryAction::Compare(id)) => {
                    if !self.library.is_selected(id) {
                        self.library.select(Some(id));
                    }
                    self.toggle_compare(ctx);
                }
                Some(LibraryAction::Grid) => {
                    self.loupe.open = false;
                    self.close_compare();
                }
                Some(LibraryAction::Remove(id)) => self.confirm_remove = Some(id),
                Some(LibraryAction::Mark(id, mark)) => {
                    if !self.library.is_selected(id) {
                        self.library.select(Some(id));
                    }
                    self.mark(mark);
                }
                None => {}
            }
        }
        if let Some(id) = self.confirm_remove {
            let name = self
                .library
                .photo(id)
                .map(|p| p.file_name.clone())
                .unwrap_or_default();
            match confirm_remove(ctx, &name) {
                Some(true) => {
                    self.confirm_remove = None;
                    self.remove_photo(id);
                }
                Some(false) => self.confirm_remove = None,
                None => {}
            }
        }
    }

    /// Remove a photo from the catalog. Its original stays where it is.
    fn remove_photo(&mut self, id: PhotoId) {
        let Some(catalog) = &self.catalog else { return };
        if self.photo.as_ref().is_some_and(|p| p.id == Some(id)) {
            self.photo = None;
        }
        self.pending_saves.forget(id);
        match catalog.remove(id) {
            Ok(()) => self.status = "Removed from the catalog; the original file was not touched.".into(),
            Err(e) => self.status = format!("Could not remove the photo: {e}"),
        }
        self.thumbs.invalidate(id);
        self.refresh_library();
    }
}
