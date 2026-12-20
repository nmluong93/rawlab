//! Merge to HDR and Merge to Panorama: the selected originals are decoded, merged and written
//! as a new DNG beside the first one on a worker, which then adds it to the catalog.

use std::path::{Path, PathBuf};

use rawlab_core::catalog::import_files;
use rawlab_core::export::write_dng;
use rawlab_core::merge::{merge_hdr, stitch};
use rawlab_core::{Catalog, EditRecipe, PhotoId, RawFrame};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{MergeKind, focal_px, merge_sources, merge_status, merged_path};

impl RawlabApp {
    /// Merge the Library's selection in the background.
    pub(super) fn merge_selected(&mut self, kind: MergeKind, ctx: &egui::Context) {
        if self.merging.is_some() {
            self.status = "A merge is already running.".into();
            return;
        }
        let Some(catalog_path) = self.catalog_path.clone().filter(|_| self.catalog.is_some()) else {
            return;
        };
        let photos: Vec<_> = self
            .library
            .selection()
            .iter()
            .filter_map(|&id| self.library.photo(id))
            .collect();
        let sources = merge_sources(&photos);
        if sources.len() < 2 {
            self.status = "Select two or more different photos to merge.".into();
            return;
        }
        self.merging = Some(kind);
        self.status = format!("{}: merging {} photos...", kind.label(), sources.len());
        let max_side = self.engine.max_image_side();
        self.jobs.spawn(ctx, move || {
            // A panic in the merge must still end it, or no merge could start again.
            let run = std::panic::AssertUnwindSafe(|| run_merge(kind, &sources, &catalog_path, max_side));
            let result = std::panic::catch_unwind(run)
                .unwrap_or_else(|_| Err("the merge failed unexpectedly".to_string()));
            Job::Merged(kind, result)
        });
    }

    pub(super) fn merge_finished(&mut self, kind: MergeKind, result: Result<(PathBuf, PhotoId), String>) {
        self.merging = None;
        let shown = result
            .as_ref()
            .map(|(path, _)| path.clone())
            .map_err(Clone::clone);
        self.status = merge_status(kind, &shown);
        if let Ok((_, id)) = result
            && self.catalog.is_some()
        {
            self.refresh_library();
            self.library.select(Some(id));
        }
    }
}

/// Decode, merge, write and import. Runs on a worker with its own catalog connection. A
/// panorama is kept within `max_side`, the largest photo the GPU can develop.
fn run_merge(
    kind: MergeKind,
    sources: &[PathBuf],
    catalog_path: &Path,
    max_side: u32,
) -> Result<(PathBuf, PhotoId), String> {
    let decoder = rawlab_core::decode::default_decoder();
    let name = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let frames = sources
        .iter()
        .map(|p| decoder.decode_file(p).map_err(|e| format!("{}: {e}", name(p))))
        .collect::<Result<Vec<RawFrame>, String>>()?;
    let metadata = decoder.read_metadata(&sources[0]).unwrap_or_default();
    let (frame, exposure) = match kind {
        MergeKind::Hdr => {
            let merged = merge_hdr(&frames).map_err(|e| e.to_string())?;
            (merged.frame, merged.exposure_ev)
        }
        MergeKind::Panorama => {
            let focal_mm = metadata.focal_length.map(|r| r.num as f32 / r.den as f32);
            let long_side = frames[0].width.max(frames[0].height);
            let crop = frames[0].lens.crop_factor;
            let focal = focal_px(focal_mm, long_side, crop);
            let pano = stitch(&frames, focal, max_side).map_err(|e| e.to_string())?;
            (pano.frame, 0.0)
        }
    };
    drop(frames);
    let out = merged_path(&sources[0], kind, |p| p.exists());
    write_dng(&out, &frame, &metadata).map_err(|e| e.to_string())?;
    drop(frame);

    let mut catalog = Catalog::open(catalog_path).map_err(|e| e.to_string())?;
    let report = import_files(&mut catalog, std::slice::from_ref(&out), decoder.as_ref());
    let Some(&id) = report.photos.first() else {
        let why = report.failed.first().map(|(_, e)| e.clone()).unwrap_or_default();
        return Err(format!(
            "{} was written but could not be added: {why}",
            name(&out)
        ));
    };
    // The merge is scaled to its darkest frame; start it at the middle frame's brightness.
    if exposure.abs() > 0.01 {
        let recipe = EditRecipe {
            exposure: ((exposure * 20.0).round() / 20.0).clamp(-5.0, 5.0),
            ..EditRecipe::default()
        };
        catalog.save_recipe(id, &recipe).map_err(|e| e.to_string())?;
    }
    Ok((out, id))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rawlab_core::catalog::import_files;
    use rawlab_core::decode::PhotoMetadata;
    use rawlab_core::export::write_dng;
    use rawlab_core::synthetic::pattern_frame;

    use super::super::tests::{TempCatalog, app};
    use crate::state::MergeKind;

    #[test]
    fn merge_to_hdr_writes_a_dng_and_adds_it_to_the_library() {
        let catalog = TempCatalog::new("merge-hdr");
        let Some(mut h) = app(&catalog) else {
            eprintln!("skipped: no GPU");
            return;
        };
        let folder = h.state().library_folder.clone().expect("library folder");
        // Two brackets of a scene, two stops apart, as files.
        let scene = |x: u32, gain: f32| {
            let v = 0.01 * 200f32.powf(x as f32 / 63.0) * gain;
            [v, v, v]
        };
        let files: Vec<_> = [(1, 0.25f32), (2, 1.0)]
            .iter()
            .map(|&(n, gain)| {
                let path = folder.join(format!("BRACKET{n}.dng"));
                let frame = pattern_frame(64, 48, |x, _| scene(x, gain));
                write_dng(&path, &frame, &PhotoMetadata::default()).unwrap();
                path
            })
            .collect();
        let decoder = rawlab_core::decode::default_decoder();
        let report = import_files(h.state_mut().catalog.as_mut().unwrap(), &files, decoder.as_ref());
        assert_eq!(report.photos.len(), 2, "{:?}", report.failed);
        let app = h.state_mut();
        app.refresh_library();
        app.library.select(Some(report.photos[0]));
        app.library.toggle(report.photos[1]);
        let ctx = h.ctx.clone();
        h.state_mut().merge_selected(MergeKind::Hdr, &ctx);
        assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
        h.run();

        let app = h.state();
        let out = folder.join("BRACKET1-HDR.dng");
        assert!(out.exists(), "{}", app.status);
        assert_eq!(
            app.status,
            "Made the HDR BRACKET1-HDR.dng. The originals are unchanged."
        );
        let id = app.library.selection()[0];
        let photo = app.library.photo(id).expect("listed");
        assert_eq!(photo.file_name, "BRACKET1-HDR.dng");
        // It opens at the brighter bracket's level.
        let recipe = app.catalog.as_ref().unwrap().recipe(id).unwrap();
        assert!((recipe.exposure - 2.0).abs() < 0.11, "{}", recipe.exposure);
        assert!(app.merging.is_none());
    }

    #[test]
    fn one_photo_is_not_enough_to_merge() {
        let catalog = TempCatalog::new("merge-one");
        let Some(mut h) = app(&catalog) else {
            eprintln!("skipped: no GPU");
            return;
        };
        let ctx = h.ctx.clone();
        h.state_mut().merge_selected(MergeKind::Panorama, &ctx);
        assert_eq!(h.state().status, "Select two or more different photos to merge.");
        assert!(h.state().merging.is_none());
    }
}
