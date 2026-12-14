//! Saving the open photo's edits to the catalog: autosave once edits settle, retry while the
//! catalog is busy, and hand unsaved edits to a worker when the photo is closed.

use std::path::Path;
use std::time::Instant;

use rawlab_core::{Catalog, CatalogError, EditRecipe, PhotoId};

use super::{RawlabApp, file_name};
use crate::jobs::Job;
use crate::state::{AUTOSAVE_RETRY, SaveTicket};

impl RawlabApp {
    /// Save the open photo's edits once they have settled, and wake up when the next save is
    /// due even if nothing else repaints.
    pub(super) fn autosave(&mut self, ctx: &egui::Context) {
        let Some(photo) = &mut self.photo else { return };
        let now = Instant::now();
        photo.autosave.observe(photo.state.revision(), now);
        match photo.autosave.due_in(now) {
            Some(wait) if wait.is_zero() => {
                self.save_recipe();
                self.save_history();
            }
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
        let ticket = self.pending_saves.hand_off(id, recipe.clone());
        self.jobs.spawn(ctx, move || {
            let result = save_with_retries(&path, id, &recipe, &ticket, 5);
            Job::RecipeSaved(id, ticket.number(), result)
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
        let ticket = self.pending_saves.start(id);
        match save_with_retries(&path, id, photo.state.recipe(), &ticket, 2) {
            Ok(_) => photo.autosave.mark_saved(photo.autosave.revision()),
            Err(e) => log::error!("edits for {} were not saved: {e}", photo.path.display()),
        }
    }

    /// The edits handed to a save worker that has not reported yet, if any.
    pub(super) fn pending_recipe(&self, id: PhotoId) -> Option<EditRecipe> {
        self.pending_saves.recipe(id).cloned()
    }

    pub(super) fn recipe_saved(&mut self, id: PhotoId, ticket: u64, result: Result<Option<bool>, String>) {
        self.pending_saves.finish(id, ticket);
        // A photo removed from the catalog meanwhile has nothing left to save.
        if self.library.photo(id).is_none() {
            return;
        }
        match result {
            Ok(Some(edited)) => self.library.set_edited(id, edited),
            // Overtaken by a newer save, which reports the photo's state itself.
            Ok(None) => {}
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
        // Announced before writing, so a worker still retrying older edits of this photo
        // skips its write instead of overwriting these.
        self.pending_saves.start(id);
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
/// already waits out the catalog's busy timeout). Returns whether the photo counts as edited,
/// or `None` when a newer save of the photo started first and this one was skipped.
fn save_with_retries(
    path: &Path,
    id: PhotoId,
    recipe: &EditRecipe,
    ticket: &SaveTicket,
    attempts: usize,
) -> Result<Option<bool>, String> {
    let mut last = String::new();
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(AUTOSAVE_RETRY);
        }
        if !ticket.is_current() {
            return Ok(None);
        }
        match Catalog::open(path).and_then(|c| c.save_recipe_if(id, recipe, || ticket.is_current())) {
            Ok(true) => return Ok(Some(*recipe != EditRecipe::default())),
            Ok(false) => return Ok(None),
            // Gone or unreadable is final; only a busy catalog is worth another try.
            Err(e @ (CatalogError::NotFound(_) | CatalogError::NewerVersion(_))) => return Err(e.to_string()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::catalog::NewPhoto;

    use super::*;
    use crate::state::PendingSaves;

    fn photo() -> NewPhoto {
        NewPhoto {
            path: PathBuf::from("/photos/_DSC0001.ARW"),
            file_size: 1,
            camera: None,
            lens: None,
            captured: None,
        }
    }

    /// A catalog file unique to one test (tests run in parallel).
    fn temp_catalog(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rawlab-app-save-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("catalog.db")
    }

    #[test]
    fn worker_save_reports_whether_the_photo_is_edited() {
        let path = temp_catalog("edited");
        let (id, _) = Catalog::open(&path).unwrap().add(&photo(), None).unwrap();
        let recipe = EditRecipe {
            exposure: 1.0,
            ..Default::default()
        };
        let mut pending = PendingSaves::default();
        let ticket = pending.start(id);
        assert_eq!(save_with_retries(&path, id, &recipe, &ticket, 2), Ok(Some(true)));
        assert_eq!(Catalog::open(&path).unwrap().recipe(id).unwrap(), recipe);
        let ticket = pending.start(id);
        assert_eq!(
            save_with_retries(&path, id, &EditRecipe::default(), &ticket, 2),
            Ok(Some(false))
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn worker_save_gives_up_at_once_on_a_removed_photo() {
        let path = temp_catalog("removed");
        Catalog::open(&path).unwrap();
        let started = Instant::now();
        // With five attempts a retry would sleep; a removed photo must fail without one.
        let ticket = PendingSaves::default().start(PhotoId(42));
        assert!(save_with_retries(&path, PhotoId(42), &EditRecipe::default(), &ticket, 5).is_err());
        assert!(started.elapsed() < AUTOSAVE_RETRY);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_older_worker_finishing_last_keeps_the_newer_edits() {
        let path = temp_catalog("out-of-order");
        let (id, _) = Catalog::open(&path).unwrap().add(&photo(), None).unwrap();
        let older = EditRecipe {
            exposure: 1.0,
            ..Default::default()
        };
        let newer = EditRecipe {
            exposure: 2.0,
            ..Default::default()
        };
        let mut pending = PendingSaves::default();
        let first = pending.hand_off(id, older.clone());
        let second = pending.hand_off(id, newer.clone());
        // The newer worker saves at once; the older one was stuck on a busy catalog and
        // only gets through afterwards.
        assert_eq!(save_with_retries(&path, id, &newer, &second, 2), Ok(Some(true)));
        assert_eq!(save_with_retries(&path, id, &older, &first, 2), Ok(None));
        assert_eq!(Catalog::open(&path).unwrap().recipe(id).unwrap(), newer);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
