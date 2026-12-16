//! The Develop module's photo: decoding it, the preview, and the thumbnail that shows its
//! edits in the Library.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rawlab_core::catalog::Snapshot;
use rawlab_core::catalog::{THUMBNAIL_SIDE, encode_thumbnail, thumbnail_size};
use rawlab_core::develop::Demosaic;
use rawlab_core::export::PixelLayout;
use rawlab_core::{AnalysisProxy, DevelopParams, PhotoId, RawFrame, as_shot_temp_tint};
use rawlab_gpu::{Engine, GpuImage};

use super::{RawlabApp, file_name};
use crate::jobs::{Decoded, Job, OpenRequest};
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

    /// The demosaic the recipe's process version asks for.
    fn wanted_demosaic(&self) -> Demosaic {
        Demosaic::for_process(self.state.recipe().process())
    }

    /// The base image on the GPU was demosaiced the way the recipe asks.
    pub(super) fn demosaic_current(&self) -> bool {
        self.image.demosaic() == self.wanted_demosaic()
    }

    fn thumbnail_stale(&self) -> bool {
        self.thumb_revision != Some(self.state.revision())
    }
}

impl RawlabApp {
    /// After a process version change (or its undo) that switches the demosaic, decode the
    /// open photo again and rebuild its base image. The sensor data is not kept after a photo
    /// is on the GPU, so this costs one decode; until it is done the old base image is shown.
    pub(super) fn reload_if_demosaic_changed(&mut self, ctx: &egui::Context) {
        let Some(photo) = &self.photo else { return };
        let wanted = photo.wanted_demosaic();
        if photo.image.demosaic() == wanted || self.reloading == Some((photo.generation, wanted)) {
            return;
        }
        self.reloading = Some((photo.generation, wanted));
        let (path, generation) = (photo.path.clone(), photo.generation);
        let engine = self.engine.clone();
        self.jobs.spawn(ctx, move || {
            let result = decode(&path).and_then(|(frame, _, _)| {
                engine
                    .load(&frame, wanted)
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            });
            Job::Reloaded(generation, wanted, result)
        });
    }

    /// A photo's base image was rebuilt for another demosaic: use it if the photo is still
    /// open and still wants that demosaic. A failed rebuild stays marked in `reloading`, so it
    /// is not started again every frame; reopening the photo tries again.
    pub(super) fn reloaded(
        &mut self,
        generation: u64,
        demosaic: Demosaic,
        result: Result<Arc<GpuImage>, String>,
    ) {
        let Some(photo) = self.photo.as_mut().filter(|p| p.generation == generation) else {
            return;
        };
        match result {
            Ok(image) => {
                self.reloading = None;
                // If the user switched back meanwhile, the next frame asks again if needed.
                if image.demosaic() == photo.wanted_demosaic() {
                    photo.image = image;
                    photo.thumb_revision = None;
                    self.rendered = None;
                }
            }
            Err(e) => {
                self.reloading = Some((generation, demosaic));
                self.status = format!("Could not reload {}: {e}", file_name(&photo.path));
            }
        }
    }
}

/// Decode a RAW file and build its Auto analysis proxy while the sensor data is in memory.
fn decode(path: &Path) -> Result<Decoded, String> {
    let t = Instant::now();
    rawlab_core::decode_file(path)
        .map(|f| {
            let proxy = Arc::new(AnalysisProxy::from_frame(&f));
            (Box::new(f), proxy, t.elapsed())
        })
        .map_err(|e| e.to_string())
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
    /// Show a photo in Develop: at once when it was decoded ahead, otherwise once it is
    /// decoded in the background.
    pub(super) fn open(&mut self, request: OpenRequest, ctx: &egui::Context) {
        // A newer request replaces one still waiting for its prefetch or its decode.
        self.open_when_prefetched = None;
        self.open_requests += 1;
        if let Some(decoded) = self.prefetch.take(&request.path) {
            self.opening = None;
            self.photo_decoded(Box::new(request), Ok(decoded), ctx);
            return;
        }
        self.opening = Some(format!("Opening {}...", file_name(&request.path)));
        self.opening_id = request.id;
        if self.prefetch.is_running(&request.path) {
            // Already being decoded ahead: open it when that finishes instead of decoding twice.
            self.open_when_prefetched = Some(request);
            return;
        }
        let number = self.open_requests;
        self.jobs.spawn(ctx, move || {
            let result = decode(&request.path);
            Job::Decoded(number, Box::new(request), result)
        });
    }

    /// A decode started by [`Self::open`] finished. Shown only if no photo was asked for
    /// since: otherwise a slow decode would replace the photo the user moved on to.
    pub(super) fn decode_finished(
        &mut self,
        request_number: u64,
        request: Box<OpenRequest>,
        result: Result<Decoded, String>,
        ctx: &egui::Context,
    ) {
        if request_number != self.open_requests {
            return;
        }
        self.opening = None;
        self.photo_decoded(request, result, ctx);
    }

    /// A photo decoded ahead is ready: open it if it was asked for meanwhile, otherwise keep it.
    pub(super) fn prefetched(&mut self, path: PathBuf, result: Result<Decoded, String>, ctx: &egui::Context) {
        let waiting = self.open_when_prefetched.take_if(|r| r.path == path);
        match (waiting, result) {
            (Some(request), result) => {
                self.prefetch.dropped(&path);
                self.opening = None;
                self.photo_decoded(Box::new(request), result, ctx);
            }
            (None, Ok(decoded)) => self.prefetch.finished(&path, decoded),
            (None, Err(e)) => {
                log::warn!("decoding {} ahead failed: {e}", path.display());
                self.prefetch.dropped(&path);
            }
        }
    }

    /// Decode the photos next to `id` in the Library order, so moving to them is instant.
    fn prefetch_neighbours(&mut self, id: Option<PhotoId>, ctx: &egui::Context) {
        let Some(id) = id else { return };
        let paths: Vec<PathBuf> = [1, -1]
            .into_iter()
            .filter_map(|step| self.library.neighbor(Some(id), step))
            .filter(|&n| n != id)
            .filter_map(|n| self.library.photo(n))
            .map(|p| p.path.clone())
            .collect();
        for path in self.prefetch.want(paths) {
            self.jobs.spawn(ctx, move || {
                let result = decode(&path);
                Job::Prefetched(path, result)
            });
        }
    }

    pub(super) fn photo_decoded(
        &mut self,
        request: Box<OpenRequest>,
        result: Result<Decoded, String>,
        ctx: &egui::Context,
    ) {
        self.opening_id = None;
        let name = file_name(&request.path);
        if !self.library.can_show(request.id) {
            self.status = format!("{name} was removed from the catalog while it was opening.");
            return;
        }
        let (mut frame, proxy, decode_time) = match result {
            Ok(ok) => ok,
            Err(e) => {
                self.status = format!("Could not open {name}: {e}");
                return;
            }
        };
        let image = match self
            .engine
            .load(&frame, Demosaic::for_process(request.recipe.process()))
        {
            Ok(image) => image,
            Err(e) => {
                self.status = format!("Could not load {name}: {e}");
                return;
            }
        };
        super::profiles::attach_camera_profiles(&self.camera_profiles, &mut frame);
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
        let request_id = request.id;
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
        // A photo the loupe asked for stays in the Library; any other opens Develop.
        if !(self.module == Module::Library && self.loupe.wants(request_id)) {
            self.module = Module::Develop;
        }
        self.prefetch_neighbours(request_id, ctx);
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
