//! Catalog backups: one when a library opens and its schedule says one is due, and Back Up
//! Catalog Now from the File menu. Each runs on a worker with its own catalog connection,
//! so the window never waits for it; closing the library stops it first.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rawlab_core::catalog::{backup_due, last_backup, open_library};

use super::RawlabApp;
use super::library_folder::unix_now;
use crate::jobs::Job;
use crate::state::{backup_status, next_backup};

/// How long closing a library waits for a running backup to stop.
const STOP_WAIT: Duration = Duration::from_secs(3);

/// The open library's backups.
#[derive(Default)]
pub(super) struct BackupState {
    /// A library just opened: see whether its scheduled backup is due.
    pub(super) check: bool,
    /// The user asked for a backup from the File menu.
    pub(super) requested: bool,
    /// A backup is running; another waits for it.
    running: bool,
    /// Asks the running backup to stop.
    stop: Arc<AtomicBool>,
    /// Turns true once the running backup's worker let go of the catalog file.
    done: Arc<AtomicBool>,
    /// The number of the latest backup started; an older one's result does not end it.
    run: u64,
}

/// Sets `done` when the worker ends, even by a panic, so closing never waits for nothing.
struct DoneGuard(Arc<AtomicBool>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl RawlabApp {
    /// Back up the open library's catalog on the next frame.
    pub(super) fn back_up_catalog_now(&mut self) {
        self.backup.requested = true;
    }

    /// Start a backup the user asked for, or the scheduled one of a library that just opened
    /// when it is due (`next_backup`).
    pub(super) fn start_due_backup(&mut self, ctx: &egui::Context) {
        if self.backup.running {
            return;
        }
        let requested = std::mem::take(&mut self.backup.requested);
        let check = std::mem::take(&mut self.backup.check);
        let Some(folder) = self.library_folder.clone() else {
            return;
        };
        let due = || backup_due(self.settings.backup, last_backup(&folder, unix_now()), unix_now());
        if let Some(manual) = next_backup(requested, check, self.library.total(), due) {
            self.start_backup(ctx, folder, manual);
        }
    }

    fn start_backup(&mut self, ctx: &egui::Context, folder: PathBuf, manual: bool) {
        self.backup.running = true;
        self.backup.run += 1;
        self.backup.stop = Arc::default();
        self.backup.done = Arc::default();
        let (stop, run) = (self.backup.stop.clone(), self.backup.run);
        let done = DoneGuard(self.backup.done.clone());
        let released = self.lock.released.clone();
        self.jobs.spawn(ctx, move || {
            let keep_going = || !stop.load(Ordering::SeqCst) && !released.load(Ordering::SeqCst);
            let result = open_library(&folder)
                .and_then(|catalog| catalog.back_up_while(unix_now(), keep_going))
                .map_err(|e| e.to_string());
            // The catalog connection is closed by now.
            drop(done);
            Job::BackedUp {
                run,
                folder,
                manual,
                result,
            }
        });
    }

    /// Stop a running backup and wait (a short while) until it has let go of the catalog
    /// file, so closing the library can empty its log and the drive can be unplugged.
    pub(super) fn stop_backup(&mut self) {
        self.backup.check = false;
        self.backup.requested = false;
        if !self.backup.running {
            return;
        }
        self.backup.stop.store(true, Ordering::SeqCst);
        let start = Instant::now();
        while !self.backup.done.load(Ordering::SeqCst) && start.elapsed() < STOP_WAIT {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A backup finished: say so when the user asked for it, or when it failed.
    pub(super) fn backed_up(
        &mut self,
        run: u64,
        folder: &Path,
        manual: bool,
        result: Result<PathBuf, String>,
    ) {
        // A stopped backup's result can arrive after the next one started.
        if run != self.backup.run {
            return;
        }
        self.backup.running = false;
        match &result {
            Ok(path) => log::info!("catalog backed up to {}", path.display()),
            Err(e) => log::warn!("could not back up the catalog: {e}"),
        }
        // A backup of a library closed meanwhile was stopped on purpose.
        if self.library_folder.as_deref() != Some(folder) || self.backup.stop.load(Ordering::SeqCst) {
            return;
        }
        if let Some(status) = backup_status(manual, &result) {
            self.status = status;
        }
    }
}
