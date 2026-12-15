//! The window shell and the two modules it switches between. All image work goes through
//! `rawlab_gpu::Engine`, all decisions worth testing through `crate::state`.
//!
//! - `shell`: [`RawlabApp`], the toolbar, status bar, shortcuts and background job results.
//! - `develop`: the open photo: decoding, the preview, thumbnails of edits.
//! - `export`: JPEG export of one photo or a batch, and export presets.
//! - `view`: the photo view: rendering the preview, zoom and pan, Before/After.
//! - `histogram`: counting the Develop histogram in the background.
//! - `crop`: the Crop & Straighten overlay, its keys and Auto straighten.
//! - `history`: the History and Snapshots panel, and storing the history.
//! - `keys`: keyboard shortcuts.
//! - `library`: the catalog: import, the grid, opening and removing photos.
//! - `masks`: the Masks tool on the photo (gradients, brush, outlines).
//! - `marks`: star ratings and pick / reject flags.
//! - `thumbnails`: grid thumbnails, loaded for display and stored after edits.
//! - `settings`: Copy / Paste, Sync and presets.
//! - `white_balance`: the white balance eyedropper.
//! - `save`: autosave of edits, with retries while the catalog is busy.
//! - `auto`: Auto requests, run on a worker and applied to the open photo.

mod auto;
mod crop;
mod develop;
mod export;
mod histogram;
mod history;
mod keys;
mod library;
mod marks;
mod masks;
mod save;
mod settings;
mod shell;
mod thumbnails;
mod view;
mod white_balance;

pub use shell::RawlabApp;

use std::path::Path;

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
