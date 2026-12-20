//! Save metadata to files (File menu, Cmd+S): an XMP sidecar beside each chosen photo's
//! original with its marks, keywords and edits, written on a worker with its own catalog
//! connection (`rawlab_core::sidecar::write_for_photos`). The originals are only read.
//! Closing the library stops the worker and waits for it, like a backup.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rawlab_core::catalog::Catalog;
use rawlab_core::sidecar::{SidecarReport, write_for_photos};
use rawlab_core::{EditRecipe, PhotoId};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{Module, metadata_targets, sidecar_status};

/// How long closing a library waits for sidecars being written.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// The running Save metadata to files.
#[derive(Default)]
pub(super) struct SidecarRun {
    running: bool,
    /// The number of the latest run; an older run's result is ignored.
    run: u64,
    /// Asks the worker to stop.
    stop: Arc<AtomicBool>,
    /// Turns true once the worker let go of the library.
    done: Arc<AtomicBool>,
}

/// Sets `done` when the worker ends, even by a panic.
struct DoneGuard(Arc<AtomicBool>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl RawlabApp {
    /// The photos Save metadata to files works on: the one in Develop, or the selection.
    fn metadata_targets(&self) -> Vec<PhotoId> {
        let open = self.photo.as_ref().and_then(|p| p.id);
        metadata_targets(self.module, open, self.library.selection())
    }

    /// Whether File > Save metadata to files can run now. Cheap: called every frame.
    pub(super) fn can_save_metadata(&self) -> bool {
        let has_targets = match self.module {
            Module::Develop => self.photo.as_ref().is_some_and(|p| p.id.is_some()),
            Module::Library => !self.library.selection().is_empty(),
        };
        !self.sidecars.running && self.catalog.is_some() && has_targets
    }

    /// Write XMP sidecars for the chosen photos, with their newest edits: the open photo's
    /// (saved first, or as they are if the save failed) and those still waiting for a save
    /// worker.
    pub(super) fn save_metadata_to_files(&mut self, ctx: &egui::Context) {
        if !self.can_save_metadata() {
            return;
        }
        let ids = self.metadata_targets();
        let Some(catalog_path) = self.catalog_path.clone() else {
            return;
        };
        self.save_recipe();
        let mut newer: HashMap<PhotoId, EditRecipe> = ids
            .iter()
            .filter_map(|&id| self.pending_recipe(id).map(|r| (id, r)))
            .collect();
        if let Some(photo) = &self.photo
            && let Some(id) = photo.id
            && photo.autosave.dirty()
        {
            newer.insert(id, photo.state.recipe().clone());
        }
        let run = &mut self.sidecars;
        run.running = true;
        run.run += 1;
        run.stop = Arc::default();
        run.done = Arc::default();
        let (n, stop, done) = (run.run, run.stop.clone(), DoneGuard(run.done.clone()));
        let released = self.lock.released.clone();
        self.status = "Saving metadata to XMP files...".into();
        self.jobs.spawn(ctx, move || {
            let keep_going = || !stop.load(Ordering::SeqCst) && !released.load(Ordering::SeqCst);
            let report = match Catalog::open(&catalog_path) {
                Ok(catalog) => write_for_photos(&catalog, &ids, &newer, keep_going),
                Err(e) => SidecarReport {
                    failed: vec![e.to_string()],
                    ..Default::default()
                },
            };
            drop(done);
            Job::SidecarsWritten { run: n, report }
        });
    }

    /// Stop sidecars being written and wait (a short while) until the worker let go of the
    /// library. Its result is then ignored.
    pub(super) fn stop_sidecars(&mut self) {
        if !self.sidecars.running {
            return;
        }
        self.sidecars.stop.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while !self.sidecars.done.load(Ordering::SeqCst) && start.elapsed() < STOP_WAIT {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.sidecars.running = false;
    }

    pub(super) fn sidecars_written(&mut self, run: u64, report: SidecarReport) {
        // A run stopped by closing the library is not reported over the closing message.
        if run != self.sidecars.run || self.sidecars.stop.load(Ordering::SeqCst) {
            return;
        }
        self.sidecars.running = false;
        self.status = sidecar_status(&report);
    }
}
