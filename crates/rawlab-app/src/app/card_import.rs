//! The import window: reading a card or folder, then copying the ticked photos into the
//! library (verified, in the background, with progress and Cancel) or adding them in place.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use rawlab_core::catalog::{
    CopyProgress, CopyReport, CopyTarget, PHOTOS_FOLDER_NAME, card_volumes, collect_raw_files, copy_photos,
    day_of, decode_thumbnail, mounted_volumes, scan_card,
};
use rawlab_core::{Catalog, PhotoId};

use super::RawlabApp;
use super::library_folder::unix_now;
use crate::jobs::{CardScan, Job};
use crate::state::{Destination, ImportDialog, ImportMode, ThumbCache, copy_fraction, copy_status};
use crate::ui::{ImportAction, import_window};

/// Previews kept as textures while the import window is open.
const PREVIEW_TEXTURES: usize = 200;
/// Previews decoded per frame, so a full card scrolls without stalling the window.
const PREVIEWS_PER_FRAME: usize = 12;

/// A copy import in progress: shared counters and the totals they count towards.
pub(super) struct CopyRun {
    pub(super) progress: Arc<CopyProgress>,
    pub(super) files: usize,
    pub(super) bytes: u64,
}

impl RawlabApp {
    /// Open the import window, reading the card right away when exactly one is plugged in.
    pub(super) fn open_import_window(&mut self, ctx: &egui::Context) {
        if self.catalog.is_none() || self.import_dialog.is_some() {
            return;
        }
        let dialog = ImportDialog::new(card_volumes(&mounted_volumes()), self.settings.copy_to.clone());
        let first = dialog.first_source();
        self.import_dialog = Some(dialog);
        self.import_previews = ThumbCache::new(PREVIEW_TEXTURES);
        if let Some(card) = first {
            self.scan_source(card, ctx);
        }
    }

    fn scan_source(&mut self, source: PathBuf, ctx: &egui::Context) {
        let (Some(dialog), Some(catalog_path)) = (&mut self.import_dialog, self.catalog_path.clone()) else {
            return;
        };
        dialog.start_scan(source.clone());
        self.import_previews = ThumbCache::new(PREVIEW_TEXTURES);
        self.jobs.spawn(ctx, move || {
            let result = Catalog::open(&catalog_path)
                .map_err(|e| e.to_string())
                .map(|catalog| {
                    let decoder = rawlab_core::decode::default_decoder();
                    let files = collect_raw_files(std::slice::from_ref(&source), decoder.extensions());
                    scan_card(&catalog, &files, decoder.as_ref())
                });
            Job::CardScanned(source, result)
        });
    }

    pub(super) fn card_scanned(&mut self, source: PathBuf, result: Result<CardScan, String>) {
        let Some(dialog) = &mut self.import_dialog else {
            return;
        };
        match result {
            Ok((photos, unreadable)) => dialog.scanned(&source, photos, unreadable),
            Err(e) => {
                dialog.scanned(&source, Vec::new(), vec![(source.clone(), e.clone())]);
                self.status = format!("Could not read {}: {e}", source.display());
            }
        }
    }

    /// Draw the import window and act on what the user chose.
    pub(super) fn import_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.import_dialog else {
            return;
        };
        let mut wanted = Vec::new();
        let action = import_window(ctx, dialog, &mut self.import_previews, &mut wanted);
        self.load_previews(&wanted, ctx);
        match action {
            Some(ImportAction::Source(source)) => self.scan_source(source, ctx),
            Some(ImportAction::ChooseSource) => {
                if let Some(folder) = rfd::FileDialog::new()
                    .set_title("Import from folder")
                    .pick_folder()
                {
                    self.scan_source(folder, ctx);
                }
            }
            Some(ImportAction::ChooseDestination) => {
                if let Some(folder) = rfd::FileDialog::new().set_title("Copy photos to").pick_folder()
                    && let Some(dialog) = &mut self.import_dialog
                {
                    dialog.destination = Destination::Folder(folder);
                }
            }
            Some(ImportAction::Import) => self.start_card_import(ctx),
            Some(ImportAction::Close) => {
                self.import_dialog = None;
                self.import_previews = ThumbCache::new(PREVIEW_TEXTURES);
            }
            None => {}
        }
    }

    /// Turn the embedded previews of the photos on screen into textures, a few per frame.
    fn load_previews(&mut self, wanted: &[usize], ctx: &egui::Context) {
        let Some(dialog) = &self.import_dialog else { return };
        let ids: Vec<PhotoId> = wanted.iter().map(|&i| PhotoId(i as i64)).collect();
        let loads = self
            .import_previews
            .start_loading(&ids[..ids.len().min(PREVIEWS_PER_FRAME)]);
        if ids.len() > loads.len() {
            ctx.request_repaint();
        }
        for load in loads {
            let jpeg = dialog
                .photos
                .get(load.id.0 as usize)
                .and_then(|p| p.thumbnail.as_deref());
            let texture = jpeg.and_then(|j| decode_thumbnail(j).ok()).map(|t| {
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([t.width as usize, t.height as usize], &t.rgba);
                ctx.load_texture(
                    format!("import-{}", load.id.0),
                    image,
                    egui::TextureOptions::LINEAR,
                )
            });
            self.import_previews.finish(load, texture);
        }
    }

    fn start_card_import(&mut self, ctx: &egui::Context) {
        // Nothing ticked: keep the window open (the Import button is disabled then anyway).
        let selected = match &self.import_dialog {
            Some(dialog) if !dialog.selected().is_empty() => dialog.selected(),
            _ => return,
        };
        let Some(dialog) = self.import_dialog.take() else {
            return;
        };
        self.import_previews = ThumbCache::new(PREVIEW_TEXTURES);
        if dialog.mode == ImportMode::Add {
            let paths = selected.into_iter().map(|p| p.photo.path).collect();
            self.import(paths, false, ctx);
            return;
        }
        let (Some(catalog_path), Some(library)) = (self.catalog_path.clone(), self.library_folder.clone())
        else {
            return;
        };
        let target = match &dialog.destination {
            Destination::ByDate => CopyTarget::ByDate(library.join(PHOTOS_FOLDER_NAME)),
            Destination::Folder(folder) => CopyTarget::Folder(folder.clone()),
        };
        self.settings.copy_to = match dialog.destination {
            Destination::ByDate => None,
            Destination::Folder(folder) => Some(folder),
        };
        self.save_settings();
        let progress = Arc::new(CopyProgress::default());
        self.copying = Some(CopyRun {
            progress: progress.clone(),
            files: selected.len(),
            bytes: selected.iter().map(|p| p.photo.file_size).sum(),
        });
        let day = day_of(unix_now());
        self.jobs.spawn(ctx, move || {
            let report = match Catalog::open(&catalog_path) {
                Ok(mut catalog) => copy_photos(&mut catalog, &selected, &target, &day, &progress),
                Err(e) => CopyReport {
                    failed: vec![(catalog_path, e.to_string())],
                    ..Default::default()
                },
            };
            Job::Copied(Box::new(report))
        });
    }

    pub(super) fn copy_finished(&mut self, report: CopyReport) {
        self.copying = None;
        let Some(library) = self.library_folder.clone() else {
            // The library was closed or taken over meanwhile; its status says so.
            return;
        };
        self.status = copy_status(&report, &library);
        self.refresh_library();
        if let Some(first) = report.photos.first() {
            self.library.select(Some(*first));
        }
    }

    /// The copy's progress bar and Cancel button, in the toolbar.
    pub(super) fn copy_progress(&mut self, ui: &mut egui::Ui) {
        let Some(run) = &self.copying else { return };
        let files = run.progress.files_done.load(Ordering::Relaxed);
        let bytes = run.progress.bytes_done.load(Ordering::Relaxed);
        let bar = egui::ProgressBar::new(copy_fraction(bytes, run.bytes))
            .desired_width(160.0)
            .text(format!("Copying {} of {}", (files + 1).min(run.files), run.files));
        ui.add(bar);
        if ui.button("Cancel").clicked() {
            run.progress.cancel.store(true, Ordering::Relaxed);
        }
        ui.ctx().request_repaint_after(Duration::from_millis(200));
    }
}
