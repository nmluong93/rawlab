//! The Develop histogram: counted in the background on a small render of the developed photo
//! (the same pipeline as the preview), at most one count at a time.

use rawlab_core::catalog::thumbnail_size;
use rawlab_core::histogram::HISTOGRAM_RENDER_SIDE;
use rawlab_core::{DevelopParams, Histogram};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{HistogramKey, before_recipe};

impl RawlabApp {
    /// Start counting the histogram for the current edits if it is out of date.
    pub(super) fn update_histogram(&mut self, ctx: &egui::Context) {
        let Some(photo) = &self.photo else { return };
        let key = HistogramKey {
            photo: photo.generation,
            revision: photo.state.revision(),
            before: self.view.before,
        };
        if !self.histogram_requests.start(key) {
            return;
        }
        let params = if key.before {
            DevelopParams::resolve(&photo.frame, &before_recipe(photo.state.recipe()))
        } else {
            photo.params()
        };
        let size = thumbnail_size(params.output_size, HISTOGRAM_RENDER_SIDE);
        let (engine, image) = (self.engine.clone(), photo.image.clone());
        self.jobs.spawn(ctx, move || {
            let result = engine
                .render_rgba(&image, &params, size)
                .map(|(_, _, px)| Box::new(Histogram::from_rgba8(&px)))
                .map_err(|e| e.to_string());
            Job::Histogram(key, result)
        });
    }

    pub(super) fn histogram_counted(&mut self, key: HistogramKey, result: Result<Box<Histogram>, String>) {
        let current = self.photo.as_ref().map_or(u64::MAX, |p| p.generation);
        if !self.histogram_requests.finished(key, current) {
            return;
        }
        match result {
            Ok(h) => self.histogram = Some(*h),
            Err(e) => log::warn!("histogram: {e}"),
        }
    }
}
