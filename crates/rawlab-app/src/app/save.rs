//! Saving the open photo's edits to the catalog: autosave once edits settle, retry while the
//! catalog is busy, and hand unsaved edits to a worker when the photo is closed.

use std::path::Path;
use std::time::Instant;

use rawlab_core::{Catalog, CatalogError, EditRecipe, PhotoId};

use super::{RawlabApp, file_name};
use crate::jobs::Job;
use crate::state::AUTOSAVE_RETRY;

impl RawlabApp {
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
        // Until the worker reports, reopening the photo uses these edits, not the catalog's.
        self.handoffs += 1;
        let ticket = self.handoffs;
        self.pending_saves.insert(id, (ticket, recipe.clone()));
        self.jobs.spawn(ctx, move || {
            Job::RecipeSaved(id, ticket, save_with_retries(&path, id, &recipe, 5))
        });
    }

    /// On quit there is no worker to hand off to: if the catalog was busy, try once more
    /// before the window closes, and log a final failure.
    pub(super) fn save_before_quit(&mut self) {
        self.save_recipe();
        let (Some(path), Some(photo)) = (self.catalog_path.clone(), &mut self.photo) else {
            return;
        };
        let Some(id) = photo.id.filter(|_| photo.autosave.dirty()) else {
            return;
        };
        match save_with_retries(&path, id, photo.state.recipe(), 2) {
            Ok(_) => photo.autosave.mark_saved(photo.autosave.revision()),
            Err(e) => log::error!("edits for {} were not saved: {e}", photo.path.display()),
        }
    }

    /// The edits handed to a save worker that has not reported yet, if any.
    pub(super) fn pending_recipe(&self, id: PhotoId) -> Option<EditRecipe> {
        self.pending_saves.get(&id).map(|(_, r)| r.clone())
    }

    pub(super) fn recipe_saved(&mut self, id: PhotoId, ticket: u64, result: Result<bool, String>) {
        // Only the latest hand-off for a photo clears its pending edits.
        if self.pending_saves.get(&id).is_some_and(|(t, _)| *t == ticket) {
            self.pending_saves.remove(&id);
        }
        // A photo removed from the catalog meanwhile has nothing left to save.
        if self.library.photo(id).is_none() {
            return;
        }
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
fn save_with_retries(path: &Path, id: PhotoId, recipe: &EditRecipe, attempts: usize) -> Result<bool, String> {
    let mut last = String::new();
    for attempt in 0..attempts {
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
