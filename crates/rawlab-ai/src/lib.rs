//! The optional AI add-on's runner. rawlab ships no models (they would break the installer
//! budget); the add-on is a folder of segmentation models the user puts in the library's
//! `Models` folder. Each model sits in a folder of its own with a `rawlab-model.json` that
//! says what it finds and how it wants its input:
//!
//! ```json
//! { "target": "subject", "model": "u2netp.onnx", "input_size": [320, 320],
//!   "mean": [0.485, 0.456, 0.406], "std": [0.229, 0.224, 0.225], "normalize": true }
//! ```
//!
//! A model takes one image, `[1, 3, height, width]` float RGB (sRGB values 0..1, then
//! `(v - mean) / std`), and gives one map, `[1, 1, h, w]` or `[1, h, w]`, of how likely each
//! pixel shows the target, 0..1 (`"output": "logits"` for raw scores, `"normalize": true` to
//! stretch it to 0..1). Everything runs on this computer: no network, ever.
//!
//! - [`find_models`]: the installed models.
//! - [`find_mask`]: run one on a rendered photo and get the mask's [`Coverage`].

use std::path::{Path, PathBuf};

use rawlab_core::recipe::{AiTarget, Coverage, MAX_COVERAGE_SIDE};
use serde::Deserialize;
use tract_onnx::prelude::*;

/// The library's folder for the add-on's models.
pub const MODELS_DIR: &str = "Models";
/// The manifest's file name.
pub const MANIFEST: &str = "rawlab-model.json";
/// Longest side of the coverage grid a mask gets.
pub const COVERAGE_SIDE: u32 = 96;
const _: () = assert!(COVERAGE_SIDE <= MAX_COVERAGE_SIDE);

/// Why a mask could not be made.
#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("no AI model for the {0} is installed")]
    NoModel(&'static str),
    #[error("the model could not run: {0}")]
    Model(String),
    #[error("the photo is empty")]
    EmptyImage,
}

/// How a model's output reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Output {
    /// Probabilities, 0..1.
    #[default]
    Probability,
    /// Raw scores; a sigmoid makes them probabilities.
    Logits,
}

/// One installed model, from its manifest.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModelInfo {
    pub target: AiTarget,
    /// The ONNX file, next to the manifest.
    pub model: PathBuf,
    /// The input's width and height.
    pub input_size: [u32; 2],
    #[serde(default = "zeros")]
    pub mean: [f32; 3],
    #[serde(default = "ones")]
    pub std: [f32; 3],
    #[serde(default)]
    pub output: Output,
    /// Stretch the output so its lowest value is 0 and its highest 1.
    #[serde(default)]
    pub normalize: bool,
}

fn zeros() -> [f32; 3] {
    [0.0; 3]
}

fn ones() -> [f32; 3] {
    [1.0; 3]
}

/// The models installed in `folder` (one folder each, with a manifest), sorted by folder name.
/// Folders without a readable manifest, or whose model file is missing, are skipped.
pub fn find_models(folder: &Path) -> Vec<ModelInfo> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.iter()
        .filter_map(|dir| {
            let text = std::fs::read_to_string(dir.join(MANIFEST)).ok()?;
            let mut info: ModelInfo = serde_json::from_str(&text).ok()?;
            // The model file is named relative to the manifest and must stay inside its folder.
            let name = info.model.file_name()?.to_owned();
            info.model = dir.join(name);
            (info.model.is_file() && info.input_size.iter().all(|&s| (1..=4096).contains(&s))).then_some(info)
        })
        .collect()
}

/// Run the first installed model for `target` on an RGBA8 sRGB render of the upright,
/// uncropped photo (`width` x `height`), and return the mask's coverage grid.
pub fn find_mask(
    models: &[ModelInfo],
    target: AiTarget,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<Coverage, AiError> {
    let model = models
        .iter()
        .find(|m| m.target == target)
        .ok_or(AiError::NoModel(target_name(target)))?;
    if width == 0 || height == 0 || rgba.len() < (width * height * 4) as usize {
        return Err(AiError::EmptyImage);
    }
    let map = run(model, rgba, width, height).map_err(|e| AiError::Model(e.to_string()))?;
    Ok(coverage(&map, width, height))
}

fn target_name(t: AiTarget) -> &'static str {
    match t {
        AiTarget::Subject => "subject",
        AiTarget::Sky => "sky",
    }
}

/// A model's output map, 0..1, `w` x `h`.
struct Map {
    w: usize,
    h: usize,
    v: Vec<f32>,
}

fn run(info: &ModelInfo, rgba: &[u8], width: u32, height: u32) -> TractResult<Map> {
    let [iw, ih] = info.input_size.map(|s| s as usize);
    let plan = tract_onnx::onnx()
        .model_for_path(&info.model)?
        .with_input_fact(0, f32::fact([1, 3, ih, iw]).into())?
        .into_optimized()?
        .into_runnable()?;
    let (w, h) = (width as usize, height as usize);
    // Nearest-neighbour resize to the input size is enough for a coarse mask.
    let input = tract_ndarray::Array4::from_shape_fn((1, 3, ih, iw), |(_, c, y, x)| {
        let sx = (x * w / iw).min(w - 1);
        let sy = (y * h / ih).min(h - 1);
        let v = rgba[(sy * w + sx) * 4 + c] as f32 / 255.0;
        (v - info.mean[c]) / info.std[c]
    });
    let out = plan.run(tvec!(Tensor::from(input).into()))?;
    let view = out[0].to_plain_array_view::<f32>()?;
    let shape = view.shape();
    if shape.len() < 2 {
        return Err(TractError::msg(format!(
            "the model's output has {} dimensions, not an image",
            shape.len()
        )));
    }
    let (mh, mw) = (shape[shape.len() - 2], shape[shape.len() - 1]);
    if mh == 0 || mw == 0 {
        return Err(TractError::msg("the model's output is empty"));
    }
    let mut v: Vec<f32> = view.iter().take(mh * mw).copied().collect();
    if info.output == Output::Logits {
        v.iter_mut().for_each(|x| *x = 1.0 / (1.0 + (-*x).exp()));
    }
    if info.normalize {
        let (lo, hi) = v.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &x| {
            (a.min(x), b.max(x))
        });
        if hi > lo {
            v.iter_mut().for_each(|x| *x = (*x - lo) / (hi - lo));
        }
    }
    Ok(Map { w: mw, h: mh, v })
}

/// The map, stretched over the photo again, as a coverage grid of [`COVERAGE_SIDE`] on the
/// photo's long side.
fn coverage(map: &Map, width: u32, height: u32) -> Coverage {
    let scale = COVERAGE_SIDE as f32 / width.max(height) as f32;
    let gw = ((width as f32 * scale).round() as u32).max(1);
    let gh = ((height as f32 * scale).round() as u32).max(1);
    let values = (0..gw * gh)
        .map(|i| {
            // Cell centre, 0..1 over the photo, then bilinear in the map.
            let u = ((i % gw) as f32 + 0.5) / gw as f32;
            let v = ((i / gw) as f32 + 0.5) / gh as f32;
            let x = (u * map.w as f32 - 0.5).clamp(0.0, (map.w - 1) as f32);
            let y = (v * map.h as f32 - 0.5).clamp(0.0, (map.h - 1) as f32);
            let (x0, y0) = (x.floor() as usize, y.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(map.w - 1), (y0 + 1).min(map.h - 1));
            let (fx, fy) = (x - x0 as f32, y - y0 as f32);
            let at = |x: usize, y: usize| map.v[y * map.w + x];
            let top = at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx;
            let bottom = at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx;
            ((top * (1.0 - fy) + bottom * fy).clamp(0.0, 1.0) * 255.0).round() as u8
        })
        .collect();
    Coverage {
        width: gw,
        height: gh,
        values,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test model folder: the tiny "red is the subject" model (red minus blue, times 10,
    /// through a sigmoid, at 32 x 32) and its manifest.
    fn install(dir: &Path, target: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/red-subject.onnx");
        std::fs::copy(data, dir.join("red.onnx")).unwrap();
        let manifest = format!(r#"{{ "target": "{target}", "model": "red.onnx", "input_size": [32, 32] }}"#);
        std::fs::write(dir.join(MANIFEST), manifest).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rawlab-ai-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn installed_models_are_found_and_broken_ones_skipped() {
        let root = temp("find");
        install(&root.join("b-subject"), "subject");
        install(&root.join("a-sky"), "sky");
        std::fs::create_dir_all(root.join("c-broken")).unwrap();
        std::fs::write(root.join("c-broken").join(MANIFEST), "{ not json").unwrap();
        // A manifest whose model is missing, or that points outside its folder.
        std::fs::create_dir_all(root.join("d-missing")).unwrap();
        std::fs::write(
            root.join("d-missing").join(MANIFEST),
            r#"{ "target": "sky", "model": "../b-subject/red.onnx", "input_size": [32, 32] }"#,
        )
        .unwrap();
        let models = find_models(&root);
        let targets: Vec<_> = models.iter().map(|m| m.target).collect();
        assert_eq!(targets, [AiTarget::Sky, AiTarget::Subject]);
        assert_eq!(models[1].std, [1.0; 3], "defaults");
        assert!(find_models(&root.join("nothing-here")).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_model_finds_the_red_half_of_the_photo() {
        let root = temp("run");
        install(&root.join("subject"), "subject");
        let models = find_models(&root);
        // 120 x 60: red on the left, blue on the right.
        let (w, h) = (120u32, 60u32);
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                if i % w < w / 2 {
                    [220, 40, 30, 255]
                } else {
                    [30, 40, 220, 255]
                }
            })
            .collect();
        let c = find_mask(&models, AiTarget::Subject, &rgba, w, h).unwrap();
        assert_eq!((c.width, c.height), (96, 48));
        let at = |x: u32, y: u32| c.values[(y * c.width + x) as usize];
        assert!(at(5, 24) > 250, "red is the subject: {}", at(5, 24));
        assert!(at(90, 24) < 5, "blue is not: {}", at(90, 24));
        // No sky model installed.
        assert!(matches!(
            find_mask(&models, AiTarget::Sky, &rgba, w, h),
            Err(AiError::NoModel("sky"))
        ));
        assert!(matches!(
            find_mask(&models, AiTarget::Subject, &[], 0, 0),
            Err(AiError::EmptyImage)
        ));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_map_is_stretched_over_the_photo() {
        // A 2 x 1 map over a 200 x 100 photo: a 96 x 48 grid, dark to bright.
        let map = Map {
            w: 2,
            h: 1,
            v: vec![0.0, 1.0],
        };
        let c = coverage(&map, 200, 100);
        assert_eq!((c.width, c.height), (COVERAGE_SIDE, 48));
        assert_eq!(c.values.first(), Some(&0));
        assert_eq!(c.values.last(), Some(&255));
    }
}
