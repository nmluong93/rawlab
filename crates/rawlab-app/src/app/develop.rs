//! The Develop module's photo: decoding it, the preview, JPEG export, and the thumbnail that
//! shows its edits in the Library.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rawlab_core::catalog::{THUMBNAIL_SIDE, encode_thumbnail, thumbnail_size};
use rawlab_core::export::{PixelLayout, export_size, lightroom_quality_to_encoder, write_jpeg_with_settings};
use rawlab_core::{AnalysisProxy, DevelopParams, PhotoId, RawFrame, as_shot_temp_tint};
use rawlab_gpu::{Engine, GpuImage};

use super::{RawlabApp, file_name};
use crate::jobs::{Job, OpenRequest};
use crate::state::{
    Autosave, EditorState, Module, can_start_export, default_export_path, export_status, preview_size,
};
use crate::ui::export_dialog;

/// The photo open in Develop.
pub(super) struct Photo {
    pub(super) path: PathBuf,
    /// Its catalog entry; `None` when the catalog could not be opened.
    pub(super) id: Option<PhotoId>,
    /// Metadata only: the sensor samples are dropped once the photo is on the GPU.
    pub(super) frame: RawFrame,
    /// Small linear copy of the photo that Auto analyses.
    pub(super) proxy: Arc<AnalysisProxy>,
    /// Shared with export and thumbnail jobs, which render off the UI thread.
    pub(super) image: Arc<GpuImage>,
    pub(super) state: EditorState,
    pub(super) decode_time: Duration,
    pub(super) autosave: Autosave,
    /// Recipe revision the catalog thumbnail shows; `None` when it shows none of them.
    pub(super) thumb_revision: Option<u64>,
}

impl Photo {
    fn params(&self) -> DevelopParams {
        DevelopParams::resolve(&self.frame, self.state.recipe())
    }

    fn thumbnail_stale(&self) -> bool {
        self.thumb_revision != Some(self.state.revision())
    }
}

/// Render the developed photo at thumbnail size and encode it for the catalog.
fn render_thumbnail(engine: &Engine, image: &GpuImage, params: &DevelopParams) -> Result<Vec<u8>, String> {
    let size = thumbnail_size(image.display_size(), THUMBNAIL_SIDE);
    let (w, h, px) = engine
        .render_rgba(image, params, size)
        .map_err(|e| e.to_string())?;
    encode_thumbnail(w, h, &px, PixelLayout::Rgba8).map_err(|e| e.to_string())
}

impl RawlabApp {
    /// Decode a photo in the background and show it in Develop when it is ready.
    pub(super) fn open(&mut self, request: OpenRequest, ctx: &egui::Context) {
        self.opening = Some(format!("Opening {}...", file_name(&request.path)));
        self.jobs.spawn(ctx, move || {
            let t = Instant::now();
            let result = rawlab_core::decode_file(&request.path)
                .map(|f| {
                    // Built here, while the sensor data is still in memory.
                    let proxy = Arc::new(AnalysisProxy::from_frame(&f));
                    (Box::new(f), proxy, t.elapsed())
                })
                .map_err(|e| e.to_string());
            Job::Decoded(Box::new(request), result)
        });
    }

    pub(super) fn photo_decoded(
        &mut self,
        request: Box<OpenRequest>,
        result: Result<(Box<RawFrame>, Arc<AnalysisProxy>, Duration), String>,
        ctx: &egui::Context,
    ) {
        let name = file_name(&request.path);
        if !self.library.can_show(request.id) {
            self.status = format!("{name} was removed from the catalog while it was opening.");
            return;
        }
        let (frame, proxy, decode_time) = match result {
            Ok(ok) => ok,
            Err(e) => {
                self.status = format!("Could not open {name}: {e}");
                return;
            }
        };
        let image = match self.engine.load(&frame) {
            Ok(image) => image,
            Err(e) => {
                self.status = format!("Could not load {name}: {e}");
                return;
            }
        };
        // Save the photo being replaced before it goes.
        self.close_photo(Some(ctx));
        let (temp, tint) = as_shot_temp_tint(&frame);
        self.status = format!(
            "{} · {} · {}x{} · decoded in {} ms",
            name,
            frame.camera_name(),
            frame.width,
            frame.height,
            decode_time.as_millis()
        );
        let has_thumbnail = request
            .id
            .and_then(|id| self.library.photo(id))
            .is_some_and(|p| p.has_thumbnail);
        self.photo = Some(Photo {
            path: request.path,
            id: request.id,
            frame: (*frame).into_metadata(),
            proxy,
            image: Arc::new(image),
            state: EditorState::from_saved(temp, tint, &request.recipe),
            decode_time,
            autosave: Autosave::new(0, Instant::now()),
            thumb_revision: has_thumbnail.then_some(0),
        });
        self.rendered = None;
        self.panel.photo_changed();
        self.module = Module::Develop;
    }

    /// Save the open photo's edits now and bring its catalog thumbnail up to date: in the
    /// background when given the UI context, otherwise (the app is closing) before returning.
    pub(super) fn close_photo(&mut self, background: Option<&egui::Context>) {
        match background {
            Some(ctx) => {
                self.save_recipe();
                self.hand_off_unsaved(ctx);
            }
            None => self.save_before_quit(),
        }
        let Some(photo) = &mut self.photo else { return };
        let Some(id) = photo.id else { return };
        if !photo.thumbnail_stale() {
            return;
        }
        photo.thumb_revision = Some(photo.state.revision());
        let params = photo.params();
        if let Some(ctx) = background {
            let (engine, image) = (self.engine.clone(), photo.image.clone());
            self.jobs.spawn(ctx, move || {
                Job::ThumbnailRendered(id, render_thumbnail(&engine, &image, &params))
            });
        } else {
            let result = render_thumbnail(&self.engine, &photo.image, &params);
            self.thumbnail_rendered(id, result);
        }
    }

    /// Ask where to save and start the export. Returns true when the export job started, so the
    /// settings dialog can stay open after a cancelled save dialog or a size error.
    pub(super) fn export(&mut self, ctx: &egui::Context) -> bool {
        if !can_start_export(self.photo.is_some(), self.exporting.is_some()) {
            return false;
        }
        let Some(photo) = &self.photo else { return false };
        let settings = self.export_settings;
        // Check the size first, so an impossible size fails before the save dialog or render.
        let size = match export_size(photo.image.display_size(), &settings) {
            Ok(size) => size,
            Err(e) => {
                self.status = format!("Export failed: {e}");
                return false;
            }
        };
        let suggested = default_export_path(&photo.path);
        let Some(target) = rfd::FileDialog::new()
            .set_directory(suggested.parent().unwrap_or(Path::new(".")))
            .set_file_name(file_name(&suggested))
            .add_filter("JPEG", &["jpg", "jpeg"])
            .save_file()
        else {
            return false;
        };
        let params = photo.params();
        let image = photo.image.clone();
        let engine = self.engine.clone();
        self.exporting = Some(export_status(&file_name(&target), &settings));
        // The render waits for the GPU and reads back every pixel, so it runs on the worker
        // thread with the JPEG encode. The UI keeps drawing and shows the spinner.
        self.jobs.spawn(ctx, move || {
            let r = engine
                .render_rgba(&image, &params, size)
                .map_err(|e| e.to_string())
                .and_then(|(w, h, px)| {
                    write_jpeg_with_settings(&target, w, h, &px, PixelLayout::Rgba8, &settings)
                        .map_err(|e| e.to_string())
                })
                .map(|q| {
                    let lowered = q < lightroom_quality_to_encoder(settings.quality);
                    (target, lowered.then_some(q))
                });
            Job::Exported(r)
        });
        true
    }

    pub(super) fn export_finished(&mut self, result: Result<(PathBuf, Option<u8>), String>) {
        self.status = match result {
            Ok((path, None)) => format!("Exported {}", path.display()),
            Ok((path, Some(q))) => format!(
                "Exported {} (quality lowered to {q} to fit the size limit)",
                path.display()
            ),
            Err(e) => format!("Export failed: {e}"),
        };
    }

    /// Show the export settings window. Returns true when the user pressed Export.
    pub(super) fn show_export_dialog(&mut self, ctx: &egui::Context) -> bool {
        let Some(photo) = &self.photo else {
            self.export_dialog = false;
            return false;
        };
        let full = photo.image.display_size();
        let busy = self.exporting.is_some();
        export_dialog(
            ctx,
            &mut self.export_settings,
            full,
            busy,
            &mut self.export_dialog,
        )
    }

    pub(super) fn show_develop(&mut self) {
        if self.photo.is_some() {
            self.module = Module::Develop;
        }
    }

    pub(super) fn photo_view(&mut self, ui: &mut egui::Ui) {
        let Some(photo) = &self.photo else {
            ui.centered_and_justified(|ui| ui.label("Open a photo from the Library"));
            return;
        };
        let avail = ui.available_size();
        let size = preview_size(
            (avail.x, avail.y),
            ui.ctx().pixels_per_point(),
            photo.image.display_size(),
        );
        let key = (photo.state.revision(), size);
        if self.rendered != Some(key) {
            let params = photo.params();
            let started = Instant::now();
            let recreated = self
                .engine
                .render_preview(&photo.image, &params, &mut self.preview, size);
            let timing = self.last_render.clone();
            self.engine.on_work_done(move || {
                *timing.lock().expect("timing lock") = Some(started.elapsed());
            });
            let view = self
                .preview
                .as_ref()
                .expect("rendered")
                .create_view(&Default::default());
            let mut r = self.renderer.write();
            match (recreated, self.preview_id) {
                (false, Some(id)) | (true, Some(id)) => r.update_egui_texture_from_wgpu_texture(
                    &self.engine.device,
                    &view,
                    wgpu::FilterMode::Linear,
                    id,
                ),
                (_, None) => {
                    self.preview_id =
                        Some(r.register_native_texture(&self.engine.device, &view, wgpu::FilterMode::Linear))
                }
            }
            self.rendered = Some(key);
        }
        if let Some(id) = self.preview_id {
            let ppp = ui.ctx().pixels_per_point();
            let points = egui::vec2(size.0 as f32 / ppp, size.1 as f32 / ppp);
            ui.centered_and_justified(|ui| {
                // Named, so screen readers and UI tests can find the photo.
                ui.image((id, points))
                    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Photo preview"));
            });
        }
    }
}
