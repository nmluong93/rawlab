//! Which library is open: choosing it at launch, opening, creating and closing libraries,
//! keeping the library's lock fresh, and this computer's settings file.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rawlab_core::catalog::{
    LIBRARY_FOLDER_NAME, LibraryLock, LockError, catalog_file, create_library, find_library, is_library,
    mounted_volumes, open_library,
};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{
    Gate, LibraryState, Module, PendingSaves, Settings, Startup, THUMB_CACHE_CAPACITY, ThumbCache,
    UI_CATALOG_BUSY_WAIT, legacy_library_folder, settings_file, startup, suggested_library_parent,
    taken_over_status,
};

/// The open library's lock and its heartbeat.
#[derive(Default)]
pub(super) struct LockState {
    pub(super) lock: Option<LibraryLock>,
    /// The heartbeat thread of the open lock is running.
    pub(super) heartbeat: bool,
    /// The library's drive went away; reported once until it is back.
    pub(super) disconnected: bool,
    /// Turns true once the library is closed or another computer took it over. Workers that
    /// write to the library (imports, the heartbeat) hold a clone and stop then.
    pub(super) released: Arc<AtomicBool>,
}

/// Unix seconds now.
pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// This computer's name as people know it ("Luong's MacBook Air"), for the library lock.
/// Read once at launch; no network is involved.
pub(super) fn computer_name() -> String {
    let run = |cmd: &str, args: &[&str]| {
        std::process::Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let mac = cfg!(target_os = "macos").then(|| run("scutil", &["--get", "ComputerName"]));
    mac.flatten()
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| run("hostname", &[]))
        .unwrap_or_else(|| "this computer".into())
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

impl RawlabApp {
    /// At launch: read this computer's settings and open the library they name, find it on
    /// another volume, or ask.
    pub(super) fn open_startup_library(&mut self) {
        let home = home();
        self.settings_path = home
            .as_deref()
            .map(|h| settings_file(h, std::env::consts::OS, |k| std::env::var_os(k)));
        self.settings = self
            .settings_path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Settings::from_json(&t))
            .unwrap_or_default();
        let legacy = home.as_deref().map(legacy_library_folder).unwrap_or_default();
        match startup(&self.settings, &legacy, is_library) {
            Startup::Open(folder) => self.open_library(&folder, false),
            Startup::Missing { folder, .. } => self.find_and_open_library(&folder),
            Startup::Choose => self.gate = Some(Gate::Choose),
        }
    }

    /// Open the library inside `parent`, creating it there first if needed, without this
    /// computer's settings (they stay unread and unsaved). UI tests and the smoke test use it.
    pub(super) fn open_library_in(&mut self, parent: &Path) {
        let existing = parent.join(LIBRARY_FOLDER_NAME);
        let folder = if is_library(&existing) {
            existing
        } else {
            match create_library(parent) {
                Ok(folder) => folder,
                Err(e) => {
                    self.gate = Some(Gate::Failed(existing, e.to_string()));
                    return;
                }
            }
        };
        self.open_library(&folder, false);
    }

    /// Open the library last seen at `folder`. When it is not there, its drive may have
    /// mounted under another name on this computer: look for it by ID on every drive.
    pub(super) fn find_and_open_library(&mut self, folder: &Path) {
        if is_library(folder) {
            self.open_library(folder, false);
            return;
        }
        let same_library = self.settings.last_library.as_deref() == Some(folder);
        let id = self.settings.last_library_id.clone().filter(|_| same_library);
        match id.and_then(|id| find_library(&mounted_volumes(), &id)) {
            Some(found) => {
                self.open_library(&found, false);
                if self.catalog.is_some() {
                    self.status = format!("Found your library at {}.", found.display());
                }
            }
            None => self.gate = Some(Gate::Missing(folder.to_path_buf())),
        }
    }

    /// Open the library at `folder` (closing the open one first). `take_over` takes the lock
    /// from another computer after the user confirmed.
    pub(super) fn open_library(&mut self, folder: &Path, take_over: bool) {
        self.close_library();
        let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        if !is_library(&folder) {
            self.gate = Some(Gate::Missing(folder));
            return;
        }
        let lock = match LibraryLock::acquire(&folder, &self.host, unix_now(), take_over) {
            Ok(lock) => lock,
            Err(LockError::Held(owner)) => {
                self.gate = Some(Gate::Locked(folder, owner));
                return;
            }
            Err(e) => {
                self.gate = Some(Gate::Failed(folder, e.to_string()));
                return;
            }
        };
        let catalog = match open_library(&folder) {
            Ok(catalog) => catalog,
            Err(e) => {
                self.gate = Some(Gate::Failed(folder, e.to_string()));
                return;
            }
        };
        if let Err(e) = catalog.set_busy_timeout(UI_CATALOG_BUSY_WAIT) {
            log::warn!("could not shorten the catalog's busy wait: {e}");
        }
        self.settings.remember(&folder, catalog.library_id().ok());
        self.save_settings();
        self.catalog = Some(catalog);
        self.catalog_path = Some(catalog_file(&folder));
        self.library_folder = Some(folder.clone());
        self.lock.lock = Some(lock);
        self.lock.released = Arc::default();
        self.lock.heartbeat = false;
        self.lock.disconnected = false;
        // Looked at on the next frame, once the library's photos are counted.
        self.backup.check = true;
        self.gate = None;
        self.reload_camera_profiles();
        self.refresh_library();
        self.status = if self.library.photos().is_empty() {
            format!(
                "Library {}. Import photos to start (Cmd+Shift+I).",
                folder.display()
            )
        } else {
            format!("Library {}", folder.display())
        };
    }

    /// Ask for a folder and make a new library in it.
    pub(super) fn pick_and_create_library(&mut self) {
        let start = home().map(|h| suggested_library_parent(&h));
        let mut dialog = rfd::FileDialog::new().set_title("Choose where to create the library");
        if let Some(start) = start.filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(start);
        }
        let Some(parent) = dialog.pick_folder() else {
            return;
        };
        match create_library(&parent) {
            Ok(folder) => self.open_library(&folder, false),
            Err(e) => self.status = format!("Could not create a library in {}: {e}", parent.display()),
        }
    }

    /// Ask for a library folder and open it.
    pub(super) fn pick_and_open_library(&mut self) {
        let Some(folder) = rfd::FileDialog::new()
            .set_title("Open a rawlab library folder")
            .pick_folder()
        else {
            return;
        };
        if is_library(&folder) {
            self.open_library(&folder, false);
        } else {
            self.status = format!(
                "{} is not a rawlab library. Pick the folder that holds rawlab-catalog.db.",
                folder.display()
            );
        }
    }

    /// Save the open photo, write everything into the catalog file and release the lock, so
    /// the drive can be unplugged. The window then offers to open or create a library.
    pub(super) fn close_library(&mut self) {
        if self.catalog.is_none() {
            return;
        }
        self.close_photo(None);
        // A backup still reading the catalog would keep its log from being emptied, and
        // sidecars still being written are on the library's drive.
        self.stop_backup();
        self.stop_sidecars();
        if let Some(catalog) = self.catalog.take()
            && let Err(e) = catalog.checkpoint()
        {
            log::warn!("could not checkpoint the catalog: {e}");
        }
        self.forget_library(Gate::Choose);
    }

    /// Drop everything that belongs to the open library (without saving) and show `gate`.
    /// Imports and copies still running stop writing to it, since its lock is let go; save
    /// workers already running keep their own tickets, so they still finish.
    fn forget_library(&mut self, gate: Gate) {
        self.lock.released.store(true, Ordering::SeqCst);
        self.stop_backup();
        self.stop_sidecars();
        if let Some(run) = &self.copying {
            run.progress.cancel.store(true, Ordering::Relaxed);
        }
        self.queued_imports.clear();
        self.photo = None;
        self.prefetch.clear();
        self.open_when_prefetched = None;
        self.module = Module::Library;
        self.catalog = None;
        self.lock.lock = None;
        self.catalog_path = None;
        self.camera_profiles = Default::default();
        self.library_folder = None;
        self.library = LibraryState::default();
        self.thumbs = ThumbCache::new(THUMB_CACHE_CAPACITY);
        self.confirm_remove = None;
        self.import_dialog = None;
        // Photo IDs are per library: edits pending for this one must not reach the next.
        self.pending_saves = PendingSaves::default();
        self.gate = Some(gate);
    }

    /// Close the library on purpose (File menu): the next launch asks which one to open.
    pub(super) fn close_library_and_forget(&mut self) {
        self.close_library();
        self.settings.forget_last();
        self.save_settings();
        self.status = "Library closed. Its drive can be unplugged now.".into();
    }

    /// Start the open library's lock heartbeat once. It runs on a thread of its own, so the
    /// lock stays fresh while the window is hidden or napping, and a slow or half-unplugged
    /// drive never freezes the window; `lock_refreshed` takes each result.
    pub(super) fn start_heartbeat(&mut self, ctx: &egui::Context) {
        let (Some(lock), Some(folder)) = (&self.lock.lock, &self.library_folder) else {
            return;
        };
        if std::mem::replace(&mut self.lock.heartbeat, true) {
            return;
        }
        let (refresher, folder) = (lock.refresher(), folder.clone());
        let stop = self.lock.released.clone();
        self.jobs.spawn_reporting(ctx, move |report| {
            refresher.keep_fresh(&stop, unix_now, std::thread::sleep, |result| {
                report(Job::LockRefreshed(folder.clone(), result));
            });
        });
    }

    /// A lock refresh finished. Notice when another computer took the library over, or its
    /// drive went away (then look again shortly).
    pub(super) fn lock_refreshed(&mut self, folder: PathBuf, result: Result<(), LockError>) {
        if self.library_folder.as_ref() != Some(&folder) {
            return;
        }
        match result {
            Ok(()) => {
                if std::mem::take(&mut self.lock.disconnected) {
                    self.status = "Library reconnected.".into();
                }
            }
            Err(LockError::Held(owner)) => {
                // Someone else writes to it now: stop using it, and every worker that would
                // still write to it (save retries too), without saving over them.
                let unsaved =
                    self.photo.as_ref().is_some_and(|p| p.autosave.dirty()) || self.pending_saves.has_any();
                self.pending_saves.forget_all();
                self.status = taken_over_status(&owner.host, unsaved);
                self.forget_library(Gate::Locked(folder, owner));
            }
            Err(e) => {
                // Most likely the drive was unplugged; the heartbeat looks again shortly.
                self.lock.disconnected = true;
                self.status = format!(
                    "Library disconnected ({e}). Plug its drive back in; your edits are kept and saved then."
                );
            }
        }
    }

    pub(super) fn save_settings(&self) {
        let Some(path) = &self.settings_path else { return };
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, self.settings.to_json()));
        if let Err(e) = written {
            log::warn!("could not save settings to {}: {e}", path.display());
        }
    }
}
