//! AI masks (Select Subject, Select Sky): render the upright, uncropped photo small, run the
//! add-on's model on a worker, and add its coverage as a new mask.

use rawlab_ai::{MODELS_DIR, find_mask, find_models};
use rawlab_core::catalog::thumbnail_size;
use rawlab_core::recipe::{AiTarget, Coverage, MaskShape};
use rawlab_core::{Crop, DevelopParams, EditRecipe};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::new_mask;

/// Longest side of the render the model looks at.
const AI_RENDER_SIDE: u32 = 640;

impl RawlabApp {
    /// Start an AI mask the Masks panel asked for.
    pub(super) fn start_ai_mask(&mut self, ctx: &egui::Context) {
        let Some(target) = self.panel.masks.ai_request.take() else {
            return;
        };
        let Some(photo) = &self.photo else { return };
        let Some(folder) = self.library_folder.as_ref().map(|f| f.join(MODELS_DIR)) else {
            self.status = "Open a library first: the AI add-on's models live in it.".into();
            return;
        };
        // Masks sit on the upright, uncropped photo; render it so, as the photo looks now.
        let level = EditRecipe {
            crop: Crop::default(),
            masks: Vec::new(),
            ..photo.state.recipe().clone()
        };
        let params = DevelopParams::resolve(&photo.frame, &level);
        let size = thumbnail_size(params.output_size, AI_RENDER_SIDE);
        let (engine, image, generation) = (self.engine.clone(), photo.image.clone(), photo.generation);
        self.panel.masks.ai_running = Some(target);
        self.jobs.spawn(ctx, move || {
            let result = engine
                .render_rgba(&image, &params, size)
                .map_err(|e| e.to_string())
                .and_then(|(w, h, px)| {
                    let models = find_models(&folder);
                    find_mask(&models, target, &px, w, h).map_err(|e| match e {
                        rawlab_ai::AiError::NoModel(_) => format!(
                            "{e}. Install the AI add-on: put its models in {}.",
                            folder.display()
                        ),
                        e => e.to_string(),
                    })
                });
            Job::AiMasked(generation, target, result)
        });
    }

    /// Add the found mask to the photo it was found on, and select it.
    pub(super) fn ai_mask_found(
        &mut self,
        generation: u64,
        target: AiTarget,
        result: Result<Coverage, String>,
    ) {
        self.panel.masks.ai_running = None;
        let Some(photo) = self.photo.as_mut().filter(|p| p.generation == generation) else {
            return;
        };
        match result {
            Ok(coverage) => {
                let masks = photo.state.recipe().masks.clone();
                let shape = MaskShape::Ai {
                    target,
                    coverage,
                    invert: false,
                };
                let mut next = masks.clone();
                next.push(new_mask(shape, &masks));
                photo.state.set_masks(next, true);
                self.panel.masks.selected = Some(masks.len());
                self.status = format!(
                    "Found the {}. Set what the mask changes in Masks.",
                    target.label().to_lowercase()
                );
            }
            Err(e) => self.status = format!("Could not find the {}: {e}", target.label().to_lowercase()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rawlab_core::recipe::{AiTarget, MaskShape};
    use rawlab_core::synthetic::pattern_frame;

    use super::super::tests::{TempCatalog, app, open_frame};

    /// Put the AI crate's test model (red is the subject) into the library's Models folder.
    fn install_test_model(library: &std::path::Path) {
        let dir = library.join(rawlab_ai::MODELS_DIR).join("red-subject");
        std::fs::create_dir_all(&dir).unwrap();
        let model = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../rawlab-ai/tests/data/red-subject.onnx"
        );
        std::fs::copy(model, dir.join("red.onnx")).unwrap();
        let manifest = r#"{ "target": "subject", "model": "red.onnx", "input_size": [32, 32] }"#;
        std::fs::write(dir.join(rawlab_ai::MANIFEST), manifest).unwrap();
    }

    #[test]
    fn select_subject_adds_a_mask_from_the_installed_model() {
        let catalog = TempCatalog::new("ai-mask");
        let Some(mut h) = app(&catalog) else {
            eprintln!("skipped: no GPU");
            return;
        };
        install_test_model(&h.state().library_folder.clone().unwrap());
        // Red on the left half, blue on the right.
        open_frame(
            &mut h,
            pattern_frame(160, 100, |x, _| {
                if x < 80 {
                    [0.6, 0.05, 0.03]
                } else {
                    [0.03, 0.05, 0.6]
                }
            }),
        );
        h.state_mut().panel.masks.ai_request = Some(AiTarget::Subject);
        let ctx = h.ctx.clone();
        h.state_mut().start_ai_mask(&ctx);
        assert_eq!(h.state().panel.masks.ai_running, Some(AiTarget::Subject));
        assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
        h.run();

        let app = h.state();
        assert_eq!(app.panel.masks.ai_running, None);
        let masks = &app.photo.as_ref().unwrap().state.recipe().masks;
        assert_eq!(masks.len(), 1, "{}", app.status);
        assert_eq!(masks[0].name, "Subject");
        let MaskShape::Ai { coverage, .. } = &masks[0].shape else {
            panic!("an AI mask")
        };
        let at = |x: u32| coverage.values[((coverage.height / 2) * coverage.width + x) as usize];
        assert!(
            at(2) > 200 && at(coverage.width - 3) < 50,
            "{:?}",
            (at(2), at(coverage.width - 3))
        );
        assert_eq!(app.panel.masks.selected, Some(0));
    }

    #[test]
    fn without_the_add_on_the_status_says_where_to_install_it() {
        let catalog = TempCatalog::new("ai-mask-missing");
        let Some(mut h) = app(&catalog) else {
            eprintln!("skipped: no GPU");
            return;
        };
        open_frame(&mut h, pattern_frame(64, 48, |_, _| [0.3; 3]));
        h.state_mut().panel.masks.ai_request = Some(AiTarget::Sky);
        let ctx = h.ctx.clone();
        h.state_mut().start_ai_mask(&ctx);
        assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
        h.run();
        let app = h.state();
        assert!(app.photo.as_ref().unwrap().state.recipe().masks.is_empty());
        assert!(
            app.status.starts_with(
                "Could not find the sky: no AI model for the sky is installed. Install the AI add-on"
            ),
            "{}",
            app.status
        );
    }
}
