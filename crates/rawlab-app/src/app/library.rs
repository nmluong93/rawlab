//! The Library module and the catalog behind it: import, the thumbnail grid, opening a photo
//! with its saved edits, and saving edits as they are made.

use std::path::{Path, PathBuf};
use std::time::Instant;

use rawlab_core::catalog::{ImportReport, Thumbnail, collect_raw_files, decode_thumbnail, import_files};
use rawlab_core::{Catalog, CatalogError, EditRecipe, PhotoId};

use super::{RawlabApp, file_name};
use crate::jobs::{Job, OpenRequest};
use crate::state::{AUTOSAVE_RETRY, Module, default_catalog_path, import_status, open_dialog_extensions};
use crate::ui::{LibraryAction, confirm_remove, library_grid, photo_info};

impl RawlabApp {
    /// Open (or create) the catalog in its default place and list its photos.
    pub(super) fn open_catalog(&mut self) {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        let Some(path) = home.map(|h| default_catalog_path(Path::new(&h))) else {
            self.status = "No home folder found, so there is no catalog: edits are not saved.".into();
            return;
        };
        match Catalog::open(&path) {
            Ok(catalog) => {
                self.catalog = Some(catalog);
                self.refresh_library();
                self.status = if self.library.photos().is_empty() {
                    "Import photos to start (Cmd+Shift+I).".into()
                } else {
                    format!("Catalog: {}", path.display())
                };
            }
            Err(e) => {
                self.status = format!(
                    "Could not open the catalog {}: {e}. Edits are not saved.",
                    path.display()
                );
            }
        }
        self.catalog_path = Some(path);
    }

    fn refresh_library(&mut self) {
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
        self.jobs.spawn(ctx, move || {
            // The worker uses its own connection; the catalog's WAL mode lets the UI keep reading.
            let result = Catalog::open(&catalog_path)
                .map_err(|e| e.to_string())
                .map(|mut catalog| {
                    let decoder = rawlab_core::decode::default_decoder();
                    let files = collect_raw_files(&inputs, decoder.extensions());
                    import_files(&mut catalog, &files, decoder.as_ref())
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
    fn open_photo(&mut self, id: PhotoId, ctx: &egui::Context) {
        self.library.select(Some(id));
        if self.photo.as_ref().is_some_and(|p| p.id == Some(id)) {
            self.module = Module::Develop;
            return;
        }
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
        match catalog.recipe(id) {
            Ok(recipe) => self.open(
                OpenRequest {
                    path,
                    id: Some(id),
                    recipe,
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
    }

    pub(super) fn library_module(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let selected = self.library.selected().and_then(|id| self.library.photo(id));
        let missing = selected.is_some_and(|p| self.library.is_missing(p.id));
        egui::Panel::right("info")
            .resizable(true)
            .default_size(260.0)
            .show(ui, |ui| photo_info(ui, selected, missing));
        let mut output = None;
        egui::CentralPanel::default().show(ui, |ui| {
            if self.library.photos().is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label("The catalog is empty. Import photos or a folder to start (Cmd+Shift+I).")
                });
                return;
            }
            // While the remove dialog is open, keys belong to it, not to the grid.
            let keys = self.confirm_remove.is_none();
            output = Some(library_grid(ui, &self.library, &mut self.thumbs, keys));
        });
        if let Some(out) = output {
            self.load_thumbnails(&out.want_thumbs, ctx);
            match out.action {
                Some(LibraryAction::Select(id)) => self.library.select(Some(id)),
                Some(LibraryAction::Open(id)) => self.open_photo(id, ctx),
                Some(LibraryAction::Remove(id)) => self.confirm_remove = Some(id),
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
        match catalog.remove(id) {
            Ok(()) => self.status = "Removed from the catalog; the original file was not touched.".into(),
            Err(e) => self.status = format!("Could not remove the photo: {e}"),
        }
        self.thumbs.invalidate(id);
        self.refresh_library();
    }

    /// Start loading the grid thumbnails that are on screen and not loaded yet: read from the
    /// catalog here (fast), decode on a worker.
    fn load_thumbnails(&mut self, wanted: &[PhotoId], ctx: &egui::Context) {
        let Some(catalog) = &self.catalog else { return };
        let ids = self.thumbs.start_loading(wanted);
        if ids.is_empty() {
            return;
        }
        let blobs: Vec<(PhotoId, Option<Vec<u8>>)> = ids
            .into_iter()
            .map(|id| (id, catalog.thumbnail(id).ok().flatten()))
            .collect();
        self.jobs.spawn(ctx, move || {
            Job::Thumbnails(
                blobs
                    .into_iter()
                    .map(|(id, jpeg)| (id, jpeg.and_then(|j| decode_thumbnail(&j).ok())))
                    .collect(),
            )
        });
    }

    pub(super) fn thumbnails_loaded(
        &mut self,
        thumbs: Vec<(PhotoId, Option<Thumbnail>)>,
        ctx: &egui::Context,
    ) {
        for (id, thumb) in thumbs {
            let texture = thumb.map(|t| {
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([t.width as usize, t.height as usize], &t.rgba);
                ctx.load_texture(format!("thumb-{}", id.0), image, egui::TextureOptions::LINEAR)
            });
            self.thumbs.finish(id, texture);
        }
    }

    /// Store a thumbnail rendered from the developed photo, and reload it in the grid.
    pub(super) fn thumbnail_rendered(&mut self, id: PhotoId, result: Result<Vec<u8>, String>) {
        let Some(catalog) = &self.catalog else { return };
        let stored = result.and_then(|jpeg| catalog.set_thumbnail(id, &jpeg).map_err(|e| e.to_string()));
        match stored {
            Ok(()) => {
                self.library.set_has_thumbnail(id);
                self.thumbs.invalidate(id);
            }
            // The photo may have been removed meanwhile; the grid keeps its old thumbnail.
            Err(e) => {
                log::warn!("thumbnail for photo {}: {e}", id.0);
                // Try again the next time the photo is left.
                if let Some(photo) = self.photo.as_mut().filter(|p| p.id == Some(id)) {
                    photo.thumb_revision = None;
                }
            }
        }
    }

    /// Save the open photo's edits once they have settled, and wake up when the next save is
    /// due even if nothing else repaints.
    pub(super) fn autosave(&mut self, ctx: &egui::Context) {
        let Some(photo) = &mut self.photo else { return };
        let now = Instant::now();
        photo.autosave.observe(photo.state.revision(), now);
        match photo.autosave.due_in(now) {
            Some(wait) if wait.is_zero() => self.save_recipe(),
            Some(wait) => ctx.request_repaint_after(wait),
            None => {}
        }
    }

    /// If the open photo still has unsaved edits (the catalog was busy), give them to a worker
    /// that keeps trying, so closing or switching the photo never drops them.
    pub(super) fn hand_off_unsaved(&mut self, ctx: &egui::Context) {
        let (Some(path), Some(photo)) = (self.catalog_path.clone(), &mut self.photo) else {
            return;
        };
        let Some(id) = photo.id.filter(|_| photo.autosave.dirty()) else {
            return;
        };
        let recipe = photo.state.recipe().clone();
        photo.autosave.mark_saved(photo.autosave.revision());
        self.jobs.spawn(ctx, move || {
            Job::RecipeSaved(id, save_with_retries(&path, id, &recipe))
        });
    }

    pub(super) fn recipe_saved(&mut self, id: PhotoId, result: Result<bool, String>) {
        match result {
            Ok(edited) => self.library.set_edited(id, edited),
            Err(e) => {
                let name = self
                    .library
                    .photo(id)
                    .map(|p| p.file_name.clone())
                    .unwrap_or_default();
                self.status = format!("Edits for {name} could not be saved: {e}");
            }
        }
    }

    /// Save the open photo's recipe to the catalog if it changed since the last save.
    pub(super) fn save_recipe(&mut self) {
        let (Some(catalog), Some(photo)) = (&self.catalog, &mut self.photo) else {
            return;
        };
        let Some(id) = photo.id else { return };
        photo.autosave.observe(photo.state.revision(), Instant::now());
        if !photo.autosave.dirty() {
            return;
        }
        let recipe = photo.state.recipe();
        match catalog.save_recipe(id, recipe) {
            Ok(()) => {
                photo.autosave.mark_saved(photo.autosave.revision());
                self.library.set_edited(id, *recipe != EditRecipe::default());
            }
            Err(e) => {
                // Keep the edits unsaved and retry later (the catalog may be busy with an
                // import); report the first failure of a run only.
                if photo.autosave.mark_failed(Instant::now()) {
                    self.status = format!(
                        "Could not save edits for {}: {e}. Retrying.",
                        file_name(&photo.path)
                    );
                }
            }
        }
    }
}

/// Save `recipe` on a worker's own connection, retrying while the catalog stays busy (each try
/// already waits out the catalog's busy timeout). Returns whether the photo counts as edited.
fn save_with_retries(path: &Path, id: PhotoId, recipe: &EditRecipe) -> Result<bool, String> {
    const ATTEMPTS: usize = 5;
    let mut last = String::new();
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(AUTOSAVE_RETRY);
        }
        match Catalog::open(path).and_then(|c| c.save_recipe(id, recipe)) {
            Ok(()) => return Ok(*recipe != EditRecipe::default()),
            // Gone or unreadable is final; only a busy catalog is worth another try.
            Err(e @ (CatalogError::NotFound(_) | CatalogError::NewerVersion(_))) => return Err(e.to_string()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}
