//! JPEG and TIFF export of one photo or a batch: the dialog, export presets, and the queue that
//! exports one photo at a time in the background.

use rawlab_core::camera_profile::Dcp;
use rawlab_core::develop::Demosaic;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rawlab_core::export::{
    Embedded, FileFormat, FileSettings, MetadataOptions, PixelLayout, Pixels, TiffInfo, exif_block,
    export_size, icc_profile, lightroom_quality_to_encoder, write_jpeg_with_settings, write_tiff,
};
use rawlab_core::presets::{
    EXPORT_PRESETS_DIR, ExportFolder, ExportPreset, delete_preset, load_presets, save_preset,
};
use rawlab_core::{DevelopParams, EditRecipe, PhotoId};
use rawlab_gpu::{Engine, GpuImage};

use super::{RawlabApp, file_name};
use crate::jobs::Job;
use crate::state::{BatchProgress, ExportSource, Module, can_start_export, naming_example, plan_targets};
use crate::ui::{ExportDialogAction, ExportDialogInfo, export_dialog};

/// What a worker needs to export one photo.
pub(super) enum ExportTask {
    /// The photo open in Develop, already on the GPU.
    Loaded {
        image: Arc<GpuImage>,
        params: Box<DevelopParams>,
    },
    /// A catalog photo, decoded by the worker, with the library's DCP profiles to pick from.
    File {
        recipe: Box<EditRecipe>,
        profiles: Arc<Vec<Arc<Dcp>>>,
    },
}

/// One photo waiting in the export queue.
pub(super) struct QueuedExport {
    source: PathBuf,
    task: ExportTask,
    target: PathBuf,
}

/// The export queue and its progress.
#[derive(Default)]
pub(super) struct ExportQueue {
    waiting: VecDeque<QueuedExport>,
    progress: Option<BatchProgress>,
    settings: FileSettings,
    metadata: Arc<MetadataOptions>,
}

impl RawlabApp {
    fn export_presets_dir(&self) -> Option<PathBuf> {
        Some(self.catalog_path.as_ref()?.parent()?.join(EXPORT_PRESETS_DIR))
    }

    pub(super) fn reload_export_presets(&mut self) {
        let Some(dir) = self.export_presets_dir() else {
            return;
        };
        let (presets, errors) = load_presets(&dir);
        self.export_presets = presets;
        if let Some((path, e)) = errors.first() {
            self.status = format!("Could not read the export preset {}: {e}", path.display());
        }
    }

    /// The photos an export covers: the open photo in Develop, the selection (in grid order)
    /// in Library.
    pub(super) fn export_sources(&self) -> Vec<ExportSource> {
        match self.module {
            Module::Develop => self
                .photo
                .iter()
                .map(|p| match p.id.and_then(|id| self.library.photo(id)) {
                    Some(c) => ExportSource::of(c),
                    None => ExportSource::file(&p.path),
                })
                .collect(),
            Module::Library => self
                .library
                .photos()
                .iter()
                .filter(|p| self.library.is_selected(p.id))
                .map(ExportSource::of)
                .collect(),
        }
    }

    /// Plan the files and start exporting. Returns true when the export started, so the
    /// dialog stays open (with its settings) after a cancelled folder choice or an error.
    pub(super) fn start_export(&mut self, ctx: &egui::Context) -> bool {
        let sources = self.export_sources();
        if !can_start_export(!sources.is_empty(), self.exporting.is_some()) {
            return false;
        }
        if self.export_options.folder == ExportFolder::Folder(PathBuf::new()) && !self.choose_export_folder()
        {
            return false;
        }
        let targets = match plan_targets(&sources, &self.export_options, Path::exists) {
            Ok(t) => t,
            Err(e) => {
                self.status = format!("Export failed: {e}");
                return false;
            }
        };
        let settings = self.export_options.settings;
        // The open photo's size is known: an impossible size fails before anything runs.
        if self.module == Module::Develop
            && let Some(Err(e)) = self
                .photo
                .as_ref()
                .map(|p| export_size(p.params().output_size, &settings))
        {
            self.status = format!("Export failed: {e}");
            return false;
        }
        let mut waiting = VecDeque::new();
        let mut progress = BatchProgress::new(sources.len(), settings.size_limit_kb());
        for (source, target) in sources.into_iter().zip(targets) {
            match self.export_task(&source) {
                Ok(task) => waiting.push_back(QueuedExport {
                    source: source.path,
                    task,
                    target,
                }),
                Err(e) => progress.finished(&file_name(&source.path), &Err(e)),
            }
        }
        self.export_queue = ExportQueue {
            waiting,
            progress: Some(progress),
            settings,
            metadata: Arc::new(self.export_options.metadata.clone()),
        };
        self.next_export(ctx);
        true
    }

    fn export_task(&self, source: &ExportSource) -> Result<ExportTask, String> {
        // The open photo is reused only while its base image matches the recipe's demosaic
        // (it is being loaded again right after a process version change). It is matched by
        // catalog id: an original and its virtual copies share one path but not their edits.
        if let Some(p) = self
            .photo
            .as_ref()
            .filter(|p| same_photo(p.id, &p.path, source) && p.demosaic_current())
        {
            return Ok(ExportTask::Loaded {
                image: p.image.clone(),
                params: Box::new(p.params()),
            });
        }
        let id = source.id.ok_or("not in the catalog")?;
        let recipe = match self.pending_recipe(id) {
            Some(r) => r,
            None => self
                .catalog
                .as_ref()
                .ok_or("no catalog")?
                .recipe(id)
                .map_err(|e| e.to_string())?,
        };
        Ok(ExportTask::File {
            recipe: Box::new(recipe),
            profiles: self.camera_profiles.clone(),
        })
    }

    /// Start the next queued photo, or report the batch when none is left.
    fn next_export(&mut self, ctx: &egui::Context) {
        let Some(next) = self.export_queue.waiting.pop_front() else {
            if let Some(p) = self.export_queue.progress.take() {
                self.status = p.summary();
            }
            self.exporting = None;
            return;
        };
        self.exporting = self.export_queue.progress.as_ref().map(BatchProgress::running);
        let (engine, settings) = (self.engine.clone(), self.export_queue.settings);
        let metadata = self.export_queue.metadata.clone();
        self.jobs.spawn(ctx, move || {
            let name = file_name(&next.source);
            let result = export_one(&engine, next, &settings, &metadata);
            Job::Exported(name, result)
        });
    }

    pub(super) fn export_finished(
        &mut self,
        name: String,
        result: Result<(PathBuf, Option<u8>), String>,
        ctx: &egui::Context,
    ) {
        if let Some(p) = &mut self.export_queue.progress {
            p.finished(&name, &result);
        }
        self.next_export(ctx);
    }

    fn choose_export_folder(&mut self) -> bool {
        match rfd::FileDialog::new().pick_folder() {
            Some(dir) => {
                self.export_options.folder = ExportFolder::Folder(dir);
                true
            }
            None => false,
        }
    }

    /// Show the export window. Returns true when the user pressed Export.
    pub(super) fn show_export_dialog(&mut self, ctx: &egui::Context) -> bool {
        let sources = self.export_sources();
        if sources.is_empty() {
            self.export_dialog = false;
            return false;
        }
        let info = ExportDialogInfo {
            count: sources.len(),
            full: (self.module == Module::Develop)
                .then(|| self.photo.as_ref().map(|p| p.params().output_size))
                .flatten(),
            example: naming_example(
                sources.first(),
                &self.export_options.template,
                self.export_options.settings.format.extension(),
            ),
            busy: self.exporting.is_some(),
        };
        let action = export_dialog(
            ctx,
            &mut self.export_options,
            &info,
            &self.export_presets,
            &mut self.export_preset_name,
            &mut self.export_dialog,
        );
        match action {
            Some(ExportDialogAction::Export) => return true,
            Some(ExportDialogAction::ChooseFolder) => {
                self.choose_export_folder();
            }
            Some(ExportDialogAction::SavePreset) => self.save_export_preset(),
            Some(ExportDialogAction::DeletePreset(i)) => self.delete_export_preset(i),
            None => {}
        }
        false
    }

    fn save_export_preset(&mut self) {
        let Some(dir) = self.export_presets_dir() else {
            return;
        };
        let preset = ExportPreset {
            name: self.export_preset_name.trim().to_string(),
            options: self.export_options.clone(),
        };
        self.status = match save_preset(&dir, &preset) {
            Ok(_) => format!("Saved the export preset {}.", preset.name),
            Err(e) => format!("Could not save the export preset: {e}"),
        };
        self.reload_export_presets();
    }

    fn delete_export_preset(&mut self, i: usize) {
        let (Some(preset), Some(dir)) = (self.export_presets.get(i), self.export_presets_dir()) else {
            return;
        };
        if let Err(e) = delete_preset(&dir, &preset.name) {
            self.status = format!("Could not delete the export preset: {e}");
        }
        self.reload_export_presets();
    }
}

/// Decode (when needed), render at the export size in the chosen color space and write one
/// JPEG or TIFF (8 or 16 bits) with that space's profile and the photo's metadata. Returns the file and the encoder quality when a size limit
/// lowered it.
fn export_one(
    engine: &Engine,
    item: QueuedExport,
    settings: &FileSettings,
    metadata: &MetadataOptions,
) -> Result<(PathBuf, Option<u8>), String> {
    let (image, params) = match item.task {
        ExportTask::Loaded { image, params } => (image, *params),
        ExportTask::File { recipe, profiles } => {
            let mut frame = rawlab_core::decode_file(&item.source).map_err(|e| e.to_string())?;
            super::profiles::attach_camera_profiles(&profiles, &mut frame);
            let demosaic = Demosaic::for_process(recipe.process());
            let image = engine.load(&frame, demosaic).map_err(|e| e.to_string())?;
            (Arc::new(image), DevelopParams::resolve(&frame, &recipe))
        }
    };
    let params = params.in_space(settings.color_space);
    let size = export_size(params.output_size, settings).map_err(|e| e.to_string())?;
    // A file whose metadata cannot be read still exports, with the creator and copyright only.
    let photo = rawlab_core::decode::default_decoder()
        .read_metadata(&item.source)
        .unwrap_or_default();
    let icc = icc_profile(settings.color_space);
    let err = |e: &dyn std::fmt::Display| e.to_string();
    if settings.format == FileFormat::Tiff {
        let info = TiffInfo {
            ppi: settings.ppi,
            space: settings.color_space,
            icc,
            photo: &photo,
            metadata,
        };
        if settings.sixteen_bit() {
            let (w, h, mut px) = engine.render_rgba16(&image, &params, size).map_err(|e| err(&e))?;
            settings.sharpening.apply_rgba16(&mut px, w, h, settings.ppi);
            write_tiff(&item.target, w, h, Pixels::Rgba16(&px), &info).map_err(|e| err(&e))?;
        } else {
            let (w, h, mut px) = engine.render_rgba(&image, &params, size).map_err(|e| err(&e))?;
            settings.sharpening.apply_rgba8(&mut px, w, h, settings.ppi);
            write_tiff(&item.target, w, h, Pixels::Rgba8(&px), &info).map_err(|e| err(&e))?;
        }
        return Ok((item.target, None));
    }
    let (w, h, mut px) = engine.render_rgba(&image, &params, size).map_err(|e| err(&e))?;
    settings.sharpening.apply_rgba8(&mut px, w, h, settings.ppi);
    let exif = exif_block(&photo, metadata, (w, h), settings.color_space);
    let embedded = Embedded {
        icc: Some(icc),
        exif: Some(&exif),
    };
    let q = write_jpeg_with_settings(&item.target, w, h, &px, PixelLayout::Rgba8, settings, embedded)
        .map_err(|e| err(&e))?;
    let lowered = q < lightroom_quality_to_encoder(settings.quality);
    Ok((item.target, lowered.then_some(q)))
}

/// Whether the open photo (`id`, `path`) is the export source: the same catalog photo, or
/// for a photo outside the catalog the same file.
fn same_photo(id: Option<PhotoId>, path: &Path, source: &ExportSource) -> bool {
    match (id, source.id) {
        (Some(a), Some(b)) => a == b,
        (None, None) => path == source.path,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn a_virtual_copy_is_not_its_original() {
        let source = |id: Option<i64>| ExportSource {
            id: id.map(PhotoId),
            path: PathBuf::from("/p/DSC01.ARW"),
            captured: None,
            camera: None,
            rating: 0,
        };
        let path = PathBuf::from("/p/DSC01.ARW");
        assert!(same_photo(Some(PhotoId(1)), &path, &source(Some(1))));
        assert!(
            !same_photo(Some(PhotoId(1)), &path, &source(Some(2))),
            "copy of the same file"
        );
        assert!(same_photo(None, &path, &source(None)));
        assert!(!same_photo(None, &path, &source(Some(1))));
    }
}
