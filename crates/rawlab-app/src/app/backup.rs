//! Catalog backups: one when a library opens and its schedule says one is due, and Back Up
//! Catalog Now from the File menu. Each runs on a worker with its own catalog connection,
//! so the window never waits for it.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use rawlab_core::catalog::{backup_due, last_backup, open_library};

use super::RawlabApp;
use super::library_folder::unix_now;
use crate::jobs::Job;
use crate::state::backup_status;

/// The open library's backups.
#[derive(Default)]
pub(super) struct BackupState {
    /// A library just opened: see whether its scheduled backup is due.
    pub(super) check: bool,
    /// The user asked for a backup from the File menu.
    pub(super) requested: bool,
    /// A backup is running; another waits for it.
    pub(super) running: bool,
}

impl RawlabApp {
    /// Back up the open library's catalog on the next frame.
    pub(super) fn back_up_catalog_now(&mut self) {
        self.backup.requested = true;
    }

    /// Start a backup the user asked for, or the scheduled one of a library that just opened
    /// when it is due. A library without photos has nothing to lose, so it is not backed up
    /// on a schedule.
    pub(super) fn start_due_backup(&mut self, ctx: &egui::Context) {
        if self.backup.running {
            return;
        }
        let Some(folder) = self.library_folder.clone() else {
            self.backup.check = false;
            self.backup.requested = false;
            return;
        };
        if std::mem::take(&mut self.backup.requested) {
            self.backup.check = false;
            self.start_backup(ctx, folder, true);
            return;
        }
        if !std::mem::take(&mut self.backup.check) || self.library.total() == 0 {
            return;
        }
        if backup_due(self.settings.backup, last_backup(&folder), unix_now()) {
            self.start_backup(ctx, folder, false);
        }
    }

    fn start_backup(&mut self, ctx: &egui::Context, folder: PathBuf, manual: bool) {
        self.backup.running = true;
        let released = self.lock.released.clone();
        self.jobs.spawn(ctx, move || {
            let result = if released.load(Ordering::SeqCst) {
                Err("the library was closed".to_string())
            } else {
                open_library(&folder)
                    .and_then(|catalog| catalog.back_up(unix_now()))
                    .map_err(|e| e.to_string())
            };
            Job::BackedUp {
                folder,
                manual,
                result,
            }
        });
    }

    /// A backup finished: say so when the user asked for it, or when it failed.
    pub(super) fn backed_up(&mut self, folder: &Path, manual: bool, result: Result<PathBuf, String>) {
        self.backup.running = false;
        if self.library_folder.as_deref() != Some(folder) {
            return;
        }
        match &result {
            Ok(path) => log::info!("catalog backed up to {}", path.display()),
            Err(e) => log::warn!("could not back up the catalog: {e}"),
        }
        if let Some(status) = backup_status(manual, &result) {
            self.status = status;
        }
    }
}
