//! Save metadata to files (File menu, Cmd+S): an XMP sidecar beside each chosen photo's
//! original with its marks, keywords and edits. Written on a worker with its own catalog
//! connection; the originals are only read.

use std::sync::atomic::Ordering;

use rawlab_core::catalog::Catalog;
use rawlab_core::sidecar::{SidecarData, SidecarWrite, write_sidecar};
use rawlab_core::{EditRecipe, PhotoId};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{Module, SidecarReport, sidecar_status};

impl RawlabApp {
    /// The photos Save metadata to files works on: the one in Develop, or the Library's
    /// selection.
    pub(super) fn metadata_targets(&self) -> Vec<PhotoId> {
        match self.module {
            Module::Develop => self.photo.iter().filter_map(|p| p.id).collect(),
            Module::Library => self
                .library
                .photos()
                .iter()
                .filter(|p| self.library.is_selected(p.id))
                .map(|p| p.id)
                .collect(),
        }
    }

    /// Write XMP sidecars for [`Self::metadata_targets`], after saving the open photo's edits.
    pub(super) fn save_metadata_to_files(&mut self, ctx: &egui::Context) {
        let ids = self.metadata_targets();
        let Some(catalog_path) = self.catalog_path.clone().filter(|_| self.catalog.is_some()) else {
            return;
        };
        if ids.is_empty() || self.writing_sidecars {
            return;
        }
        // The sidecar carries the edits as they are now, not as last autosaved.
        self.save_recipe();
        self.writing_sidecars = true;
        self.status = "Saving metadata to XMP files...".into();
        let released = self.lock.released.clone();
        self.jobs.spawn(ctx, move || {
            let report = match Catalog::open(&catalog_path) {
                Ok(catalog) => write_all(&catalog, &ids, || !released.load(Ordering::SeqCst)),
                Err(e) => SidecarReport {
                    failed: vec![e.to_string()],
                    ..Default::default()
                },
            };
            Job::SidecarsWritten(report)
        });
    }

    pub(super) fn sidecars_written(&mut self, report: SidecarReport) {
        self.writing_sidecars = false;
        self.status = sidecar_status(&report);
    }
}

/// Write the sidecar of each photo in `ids`, while `keep_going` (the library is still open).
fn write_all(catalog: &Catalog, ids: &[PhotoId], keep_going: impl Fn() -> bool) -> SidecarReport {
    let mut report = SidecarReport::default();
    for &id in ids {
        if !keep_going() {
            report.failed.push("stopped: the library was closed".into());
            break;
        }
        let photo = match catalog.photo(id) {
            Ok(p) => p,
            Err(e) => {
                report.failed.push(e.to_string());
                continue;
            }
        };
        if photo.copy.is_some() {
            report.copies += 1;
            continue;
        }
        let recipe = match photo.edited.then(|| catalog.recipe(id)).transpose() {
            Ok(r) => r.filter(|r| *r != EditRecipe::default()),
            Err(e) => {
                report.failed.push(format!("{}: {e}", photo.file_name));
                continue;
            }
        };
        let data = SidecarData {
            rating: photo.rating,
            flag: photo.flag,
            label: photo.label,
            keywords: &photo.keywords,
            recipe: recipe.as_ref(),
        };
        match write_sidecar(&photo.path, &data) {
            Ok(SidecarWrite::Written(_)) => report.written += 1,
            Ok(SidecarWrite::KeptForeign(_)) => report.kept_foreign.push(photo.file_name.clone()),
            Err(e) => report.failed.push(format!("{}: {e}", photo.file_name)),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rawlab_core::catalog::{ColorLabel, NewPhoto};
    use rawlab_core::sidecar::sidecar_recipe;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rawlab-sidecars-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sidecars_carry_marks_and_edits_and_skip_copies_and_foreign_files() {
        let dir = folder("write-all");
        let mut catalog = Catalog::open(&dir.join("rawlab-catalog.db")).unwrap();
        let mut add = |name: &str| {
            let path = dir.join(name);
            std::fs::write(&path, b"raw").unwrap();
            let photo = NewPhoto {
                path,
                file_size: 3,
                ..Default::default()
            };
            catalog.add(&photo, None).unwrap().0
        };
        let (a, b) = (add("A.ARW"), add("B.ARW"));
        let bright = EditRecipe {
            exposure: 1.0,
            ..EditRecipe::default()
        };
        catalog.save_recipe(a, &bright).unwrap();
        catalog.set_rating(&[a], 4).unwrap();
        catalog.set_label(&[a], ColorLabel::Blue).unwrap();
        let copy = catalog.create_virtual_copy(a, None).unwrap();
        let foreign = "<x:xmpmeta/>";
        std::fs::write(dir.join("B.xmp"), foreign).unwrap();

        let report = write_all(&catalog, &[a, b, copy], || true);
        assert_eq!(report.written, 1, "{report:?}");
        assert_eq!(report.copies, 1);
        assert_eq!(report.kept_foreign, vec!["B.ARW".to_string()]);
        let text = std::fs::read_to_string(dir.join("A.xmp")).unwrap();
        assert!(text.contains("xmp:Rating=\"4\"") && text.contains("xmp:Label=\"Blue\""));
        assert_eq!(sidecar_recipe(&text).unwrap().unwrap(), bright);
        assert_eq!(std::fs::read_to_string(dir.join("B.xmp")).unwrap(), foreign);
        assert_eq!(std::fs::read(dir.join("A.ARW")).unwrap(), b"raw");

        let stopped = write_all(&catalog, &[a], || false);
        assert_eq!((stopped.written, stopped.failed.len()), (0, 1));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
