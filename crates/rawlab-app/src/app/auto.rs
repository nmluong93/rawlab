//! Auto in the window shell: starting a request on a worker and taking its result.

use std::path::PathBuf;

use crate::jobs::Job;
use crate::state::{AutoResult, AutoTarget, run_auto};

use super::RawlabApp;

impl RawlabApp {
    /// Start an Auto request on a worker thread, unless one is already running.
    pub(super) fn start_auto(&mut self, target: AutoTarget, ctx: &egui::Context) {
        let Some(photo) = &self.photo else { return };
        if self.auto_running {
            self.status = "Auto is still working; try again in a moment.".into();
            return;
        }
        self.auto_running = true;
        let (path, revision) = (photo.path.clone(), photo.state.revision());
        let (proxy, frame, recipe) = (
            photo.proxy.clone(),
            photo.frame.clone(),
            photo.state.recipe().clone(),
        );
        self.jobs.spawn(ctx, move || Job::Auto {
            path,
            revision,
            target,
            result: run_auto(target, &proxy, &frame, &recipe),
        });
    }

    /// Apply a finished Auto result to the photo it was made for, if it is still current.
    pub(super) fn auto_finished(
        &mut self,
        path: PathBuf,
        revision: u64,
        target: AutoTarget,
        result: AutoResult,
    ) {
        if let Some(p) = self.photo.as_mut().filter(|p| p.path == path)
            && !p.state.apply_auto(revision, target, result)
            && result == AutoResult::WhiteBalance(None)
        {
            self.status = "Auto white balance found nothing to go by; kept as is.".into();
        }
    }
}
