//! The Develop module's photo: decoding it, the preview, and the thumbnail that shows its
//! edits in the Library.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rawlab_core::catalog::Snapshot;
use rawlab_core::catalog::{THUMBNAIL_SIDE, encode_thumbnail, thumbnail_size};
use rawlab_core::export::PixelLayout;
use rawlab_core::{AnalysisProxy, DevelopParams, PhotoId, RawFrame, as_shot_temp_tint};
use rawlab_gpu::{Engine, GpuImage};

use super::{RawlabApp, file_name};
use crate::jobs::{Job, OpenRequest};
use crate::state::{Autosave, EditorState, Module};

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
    /// Which opening this is (a counter), so results for an earlier photo are recognised.
    pub(super) generation: u64,
    /// Its snapshots (named recipes), oldest first.
    pub(super) snapshots: Vec<Snapshot>,
    /// History revision last stored in the catalog.
    pub(super) history_saved: Option<u64>,
}

impl Photo {
    pub(super) fn params(&self) -> DevelopParams {
        DevelopParams::resolve(&self.frame, self.state.recipe())
    }

    fn thumbnail_stale(&self) -> bool {
        self.thumb_revision != Some(self.state.revision())
    }
}

/// Render the developed photo at thumbnail size and encode it for the catalog.
fn render_thumbnail(engine: &Engine, image: &GpuImage, params: &DevelopParams) -> Result<Vec<u8>, String> {
    let size = thumbnail_size(params.output_size, THUMBNAIL_SIDE);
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
        let snapshots = self.load_snapshots(request.id);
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
            state: EditorState::from_saved(temp, tint, &request.recipe, request.history),
            decode_time,
            autosave: Autosave::new(0, Instant::now()),
            thumb_revision: has_thumbnail.then_some(0),
            generation: self.opened,
            snapshots,
            history_saved: None,
        });
        self.opened += 1;
        self.histogram = None;
        self.rendered = None;
        self.panel.photo_changed();
        self.view.photo_changed();
        self.module = Module::Develop;
    }

    /// Save the open photo's edits now and bring its catalog thumbnail up to date: in the
    /// background when given the UI context, otherwise (the app is closing) before returning.
    pub(super) fn close_photo(&mut self, background: Option<&egui::Context>) {
        self.save_history();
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

    pub(super) fn show_develop(&mut self) {
        if self.photo.is_some() {
            self.module = Module::Develop;
        }
    }
}
