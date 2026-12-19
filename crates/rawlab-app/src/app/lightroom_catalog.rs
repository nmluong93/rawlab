//! Import Lightroom catalog: pick a `.lrcat`, then read a copy of it and add its photos,
//! marks and edits to the open library on a worker. The catalog is only read.

use std::path::{Path, PathBuf};

use rawlab_core::Catalog;
use rawlab_core::lightroom::{CatalogImport, import_catalog, read_catalog};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::catalog_import_status;

impl RawlabApp {
    pub(super) fn pick_lightroom_catalog(&mut self, ctx: &egui::Context) {
        if let Some(lrcat) = rfd::FileDialog::new()
            .set_title("Import Lightroom catalog")
            .add_filter("Lightroom catalog", &["lrcat"])
            .pick_file()
        {
            self.import_lightroom_catalog(lrcat, ctx);
        }
    }

    /// Import the Lightroom catalog at `lrcat` into the open library, in the background.
    pub(super) fn import_lightroom_catalog(&mut self, lrcat: PathBuf, ctx: &egui::Context) {
        let Some(catalog_path) = self.catalog_path.clone().filter(|_| self.catalog.is_some()) else {
            self.status = "Open a library first to import a Lightroom catalog into it.".into();
            return;
        };
        if self.importing.is_some() {
            self.status = "Wait for the running import to finish.".into();
            return;
        }
        self.importing = Some("Importing the Lightroom catalog...".into());
        let released = self.lock.released.clone();
        self.jobs.spawn(ctx, move || {
            Job::LightroomImported(run_import(&lrcat, &catalog_path, || {
                !released.load(std::sync::atomic::Ordering::SeqCst)
            }))
        });
    }

    pub(super) fn lightroom_catalog_imported(&mut self, result: Result<CatalogImport, String>) {
        self.importing = None;
        if self.catalog.is_none() {
            return;
        }
        self.refresh_library();
        self.status = match result {
            Ok(report) => catalog_import_status(&report),
            Err(e) => format!("Could not import the Lightroom catalog: {e}"),
        };
    }
}

/// Read a copy of the Lightroom catalog and import it with a connection of the worker's own.
fn run_import(
    lrcat: &Path,
    catalog_path: &Path,
    keep_going: impl Fn() -> bool,
) -> Result<CatalogImport, String> {
    let lr = read_catalog(lrcat, &std::env::temp_dir()).map_err(|e| e.to_string())?;
    let mut catalog = Catalog::open(catalog_path).map_err(|e| e.to_string())?;
    let decoder = rawlab_core::decode::default_decoder();
    let dir = lrcat.parent().unwrap_or(Path::new("/"));
    Ok(import_catalog(
        &mut catalog,
        &lr,
        dir,
        decoder.as_ref(),
        keep_going,
    ))
}
