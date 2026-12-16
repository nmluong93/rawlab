//! Grid thumbnails: loading them from the catalog for display, and storing the ones rendered
//! from edits.

use rawlab_core::PhotoId;
use rawlab_core::catalog::{Thumbnail, decode_thumbnail};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::ThumbLoad;

impl RawlabApp {
    /// Start loading the grid thumbnails that are on screen and not loaded yet: read from the
    /// catalog here (fast), decode on a worker.
    pub(super) fn load_thumbnails(&mut self, wanted: &[PhotoId], ctx: &egui::Context) {
        let Some(catalog) = &self.catalog else { return };
        let loads = self.thumbs.start_loading(wanted);
        if loads.is_empty() {
            return;
        }
        let blobs: Vec<(ThumbLoad, Option<Vec<u8>>)> = loads
            .into_iter()
            .map(|load| (load, catalog.thumbnail(load.id).ok().flatten()))
            .collect();
        self.jobs.spawn(ctx, move || {
            Job::Thumbnails(
                blobs
                    .into_iter()
                    .map(|(load, jpeg)| (load, jpeg.and_then(|j| decode_thumbnail(&j).ok())))
                    .collect(),
            )
        });
    }

    pub(super) fn thumbnails_loaded(
        &mut self,
        thumbs: Vec<(ThumbLoad, Option<Thumbnail>)>,
        ctx: &egui::Context,
    ) {
        for (load, thumb) in thumbs {
            let texture = thumb.map(|t| {
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([t.width as usize, t.height as usize], &t.rgba);
                ctx.load_texture(
                    format!("thumb-{}", load.id.0),
                    image,
                    egui::TextureOptions::LINEAR,
                )
            });
            self.thumbs.finish(load, texture);
        }
    }

    /// Store a thumbnail rendered from the developed photo, and reload it in the grid.
    pub(super) fn thumbnail_rendered(&mut self, id: PhotoId, result: Result<Vec<u8>, String>) {
        let Some(catalog) = &self.catalog else { return };
        let stored = result.and_then(|jpeg| catalog.set_thumbnail(id, &jpeg).map_err(|e| e.to_string()));
        match stored {
            Ok(()) => {
                self.library.set_has_thumbnail(id);
                self.thumbs.invalidate(id);
                // The edits changed: the compare view renders the photo again.
                self.compare_renders.invalidate(id);
            }
            // The photo may have been removed meanwhile; the grid keeps its old thumbnail.
            Err(e) => {
                log::warn!("thumbnail for photo {}: {e}", id.0);
                // Try again the next time the photo is left.
                if let Some(photo) = self.photo.as_mut().filter(|p| p.id == Some(id)) {
                    photo.thumb_revision = None;
                }
            }
        }
    }
}
