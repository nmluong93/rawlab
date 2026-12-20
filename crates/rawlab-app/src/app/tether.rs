//! Tethered capture: watch the folder a camera's tethering app saves into, and import and
//! open each new photo.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::RawlabApp;
use crate::state::{TETHER_POLL, TetherWatch};

impl RawlabApp {
    /// Ask for the folder to watch, then start.
    pub(super) fn pick_tether_folder(&mut self) {
        if let Some(folder) = rfd::FileDialog::new()
            .set_title("Folder your camera app saves into")
            .pick_folder()
        {
            self.start_tether(folder);
        }
    }

    /// Start watching `folder`; the files in it now are left alone.
    pub(super) fn start_tether(&mut self, folder: PathBuf) {
        let existing = raw_files(&folder).into_iter().map(|(p, _)| p);
        let watch = TetherWatch::start(folder, existing);
        self.status = watch.status();
        self.tether = Some(watch);
        self.tether_polled = Some(Instant::now());
    }

    pub(super) fn stop_tether(&mut self) {
        if let Some(w) = self.tether.take() {
            self.status = format!("Stopped watching {}.", w.folder().display());
        }
    }

    /// Look at the watched folder once a second (or now, when `force`), importing and opening
    /// what has arrived.
    pub(super) fn tether_tick(&mut self, ctx: &egui::Context, force: bool) {
        let Some(watch) = &mut self.tether else { return };
        let due = self.tether_polled.is_none_or(|t| t.elapsed() >= TETHER_POLL);
        if !(due || force) {
            return;
        }
        self.tether_polled = Some(Instant::now());
        let mut ready = watch.poll(raw_files(watch.folder()));
        ctx.request_repaint_after(TETHER_POLL);
        if ready.is_empty() {
            return;
        }
        // The newest shot is the one to open.
        ready.reverse();
        self.import(ready, true, ctx);
    }
}

/// The RAW files directly in `folder`, with their sizes.
fn raw_files(folder: &Path) -> Vec<(PathBuf, u64)> {
    let decoder = rawlab_core::decode::default_decoder();
    let exts = decoder.extensions();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            let ext = path.extension()?.to_string_lossy().to_lowercase();
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            exts.contains(&ext.as_str()).then_some((path, meta.len()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rawlab_core::decode::PhotoMetadata;
    use rawlab_core::export::write_dng;
    use rawlab_core::synthetic::flat_frame;

    use egui_kittest::kittest::Queryable as _;

    use super::super::tests::{TempCatalog, app};

    #[test]
    fn a_shot_saved_into_the_watched_folder_is_imported_and_opened() {
        let catalog = TempCatalog::new("tether");
        let Some(mut h) = app(&catalog) else {
            eprintln!("skipped: no GPU");
            return;
        };
        let folder = h.state().library_folder.clone().unwrap().join("Tether");
        std::fs::create_dir_all(&folder).unwrap();
        let before = folder.join("BEFORE.dng");
        write_dng(&before, &flat_frame(32, 24, [0.3; 3]), &PhotoMetadata::default()).unwrap();
        h.get_by_label("Tether...");
        h.state_mut().start_tether(folder.clone());
        assert!(h.state().status.starts_with("Tethered:"));
        h.run_steps(1);
        // The toolbar offers to stop.
        h.get_by_label("Stop tethering");

        let shot = folder.join("SHOT0001.dng");
        write_dng(&shot, &flat_frame(32, 24, [0.5; 3]), &PhotoMetadata::default()).unwrap();
        let ctx = h.ctx.clone();
        // First look: just arrived. Second look: same size, so complete.
        h.state_mut().tether_tick(&ctx, true);
        assert!(h.state().importing.is_none());
        h.state_mut().tether_tick(&ctx, true);
        // The import, then the decode of the opened photo (the window shows a spinner meanwhile).
        for _ in 0..50 {
            assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
            h.run_steps(2);
            if h.state().photo.is_some() {
                break;
            }
        }

        let app = h.state();
        let names: Vec<_> = app.library.photos().iter().map(|p| p.file_name.clone()).collect();
        assert_eq!(names, ["SHOT0001.dng"], "the file there before is left alone");
        assert_eq!(
            app.photo.as_ref().map(|p| p.path.clone()),
            Some(shot.canonicalize().unwrap())
        );

        h.get_by_label("Stop tethering").click();
        h.run_steps(2);
        assert!(h.state().tether.is_none());
    }
}
