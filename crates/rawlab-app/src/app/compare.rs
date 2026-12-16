//! The Library compare view: opening and closing it, rendering each photo of the pair with
//! its edits in the background, and drawing the two panes.

use std::sync::Arc;

use rawlab_core::catalog::thumbnail_size;
use rawlab_core::develop::Demosaic;
use rawlab_core::{DevelopParams, EditRecipe, PhotoId};
use rawlab_gpu::{Engine, GpuImage};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{COMPARE_CACHE_CAPACITY, COMPARE_RENDER_SIDE, Module, ThumbCache, ThumbLoad};
use crate::ui::{CompareAction, LibraryAction, PaneImage, compare_bar, compare_keys, compare_pane};

/// RGBA8 pixels of a compare render: width, height, pixels.
type CompareImage = (u32, u32, Vec<u8>);

/// Where a compare render gets its photo: the one open in Develop (already on the GPU), or
/// its original, decoded in the job.
enum Source {
    Open(Arc<GpuImage>, Box<DevelopParams>),
    File(std::path::PathBuf, Box<EditRecipe>),
}

impl RawlabApp {
    /// C: compare the selection (or the active photo and the next one), or back to the grid
    /// when the compare view is up.
    pub(super) fn toggle_compare(&mut self, ctx: &egui::Context) {
        if self.module == Module::Library && self.compare.open {
            self.close_compare();
            return;
        }
        self.show_library(ctx);
        if self.compare.start(&mut self.library) {
            self.loupe.open = false;
        } else {
            self.status = "Select a photo, with at least one other in the Library, to compare.".into();
        }
    }

    /// Back to the grid, dropping the large compare renders.
    pub(super) fn close_compare(&mut self) {
        self.compare.open = false;
        self.compare_renders = ThumbCache::new(COMPARE_CACHE_CAPACITY);
    }

    /// The compare view: the bar, then the select and the candidate side by side.
    pub(super) fn compare_view(&mut self, ui: &mut egui::Ui) -> Option<LibraryAction> {
        self.compare.follow(self.library.selected());
        let pair = self.compare.pair();
        self.render_for_compare(&pair, ui.ctx());
        let select = self.compare.select.and_then(|id| self.library.photo(id)).cloned();
        let candidate = self
            .compare
            .candidate
            .and_then(|id| self.library.photo(id))
            .cloned();
        let mut action = compare_bar(ui, select.as_ref(), candidate.as_ref());
        ui.separator();
        if self.confirm_remove.is_none()
            && let Some(a) = compare_keys(ui, self.library.selected())
        {
            action = Some(a);
        }
        let active = self.library.selected();
        let mut clicked = None;
        ui.columns(2, |cols| {
            for (ui, (photo, title)) in cols
                .iter_mut()
                .zip([(select, "Select"), (candidate, "Candidate")])
            {
                let id = photo.as_ref().map(|p| p.id);
                let texture = id.and_then(|id| self.compare_renders.get(id)).cloned();
                let failed = id.is_some_and(|id| self.compare_renders.failed(id));
                let image = match &texture {
                    Some(t) => PaneImage::Ready(t),
                    None if failed => PaneImage::Failed,
                    None => PaneImage::Pending,
                };
                if compare_pane(ui, title, photo.as_ref(), image, id == active) {
                    clicked = id;
                }
            }
        });
        if let Some(id) = clicked {
            self.library.select(Some(id));
        }
        match action? {
            CompareAction::Step(step) => self.compare.step_candidate(&mut self.library, step),
            CompareAction::Swap => self.compare.swap(),
            CompareAction::Promote => self.compare.promote(&mut self.library),
            CompareAction::Library(a) => return Some(a),
        }
        None
    }

    /// Start renders for the photos of the pair that have none yet.
    fn render_for_compare(&mut self, pair: &[PhotoId], ctx: &egui::Context) {
        for load in self.compare_renders.start_loading(pair) {
            let source = match self.compare_source(load.id) {
                Ok(source) => source,
                Err(e) => {
                    log::warn!("compare photo {}: {e}", load.id.0);
                    self.compare_renders.finish(load, None);
                    continue;
                }
            };
            let engine = self.engine.clone();
            let profiles = self.camera_profiles.clone();
            self.jobs.spawn(ctx, move || {
                Job::CompareRendered(load, render_compare(&engine, source, &profiles))
            });
        }
    }

    /// The photo to render with its current edits: the open photo as it is now, or the
    /// original with the edits waiting to be saved or else the saved ones.
    fn compare_source(&self, id: PhotoId) -> Result<Source, String> {
        if let Some(p) = self
            .photo
            .as_ref()
            .filter(|p| p.id == Some(id) && p.demosaic_current())
        {
            return Ok(Source::Open(p.image.clone(), Box::new(p.params())));
        }
        let photo = self.library.photo(id).ok_or("not in the Library")?;
        if !photo.path.exists() {
            return Err(format!("the original is missing: {}", photo.path.display()));
        }
        let recipe = match self.pending_recipe(id) {
            Some(r) => r,
            None => self
                .catalog
                .as_ref()
                .ok_or("no catalog")?
                .recipe(id)
                .map_err(|e| e.to_string())?,
        };
        Ok(Source::File(photo.path.clone(), Box::new(recipe)))
    }

    /// A compare render finished: keep it as a texture (or the failure, so it is not retried).
    pub(super) fn compare_rendered(
        &mut self,
        load: ThumbLoad,
        result: Result<CompareImage, String>,
        ctx: &egui::Context,
    ) {
        let texture = match result {
            Ok((w, h, px)) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
                Some(ctx.load_texture(
                    format!("compare-{}", load.id.0),
                    image,
                    egui::TextureOptions::LINEAR,
                ))
            }
            Err(e) => {
                log::warn!("compare photo {}: {e}", load.id.0);
                None
            }
        };
        self.compare_renders.finish(load, texture);
    }
}

/// Render a photo with its edits, fit into [`COMPARE_RENDER_SIDE`].
fn render_compare(
    engine: &Engine,
    source: Source,
    profiles: &[Arc<rawlab_core::camera_profile::Dcp>],
) -> Result<CompareImage, String> {
    let (image, params) = match source {
        Source::Open(image, params) => (image, *params),
        Source::File(path, recipe) => {
            let mut frame = rawlab_core::decode_file(&path).map_err(|e| e.to_string())?;
            super::profiles::attach_camera_profiles(profiles, &mut frame);
            let demosaic = Demosaic::for_process(recipe.process());
            let image = engine.load(&frame, demosaic).map_err(|e| e.to_string())?;
            (Arc::new(image), DevelopParams::resolve(&frame, &recipe))
        }
    };
    let size = thumbnail_size(params.output_size, COMPARE_RENDER_SIDE);
    engine
        .render_rgba(&image, &params, size)
        .map_err(|e| e.to_string())
}
