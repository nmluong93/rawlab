//! File and view helpers: export naming, the Open dialog's formats, preview sizing.

use std::path::{Path, PathBuf};

/// Size in pixels of the preview texture: the image fitted inside the view, never larger than
/// the image itself.
pub fn preview_size(view_points: (f32, f32), pixels_per_point: f32, image: (u32, u32)) -> (u32, u32) {
    let (iw, ih) = (image.0.max(1) as f32, image.1.max(1) as f32);
    let (vw, vh) = (
        view_points.0.max(1.0) * pixels_per_point,
        view_points.1.max(1.0) * pixels_per_point,
    );
    let scale = (vw / iw).min(vh / ih).min(1.0);
    (
        ((iw * scale).round() as u32).max(1),
        ((ih * scale).round() as u32).max(1),
    )
}

/// Extensions for the Open dialog: the formats the decoder can open, in lower and upper case
/// (some platforms match filters case-sensitively).
pub fn open_dialog_extensions() -> Vec<String> {
    rawlab_core::decode::default_decoder()
        .extensions()
        .iter()
        .flat_map(|e| [e.to_string(), e.to_ascii_uppercase()])
        .collect()
}

/// Default export location: next to the RAW, same name, `.jpg`, never overwriting a file.
pub fn default_export_path(raw: &Path) -> PathBuf {
    let dir = raw.parent().unwrap_or(Path::new("."));
    let stem = raw.file_stem().and_then(|s| s.to_str()).unwrap_or("export");
    let mut candidate = dir.join(format!("{stem}.jpg"));
    let mut n = 1;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}-{n}.jpg"));
        n += 1;
    }
    candidate
}
