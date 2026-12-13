//! The window shell and the two modules it switches between. All image work goes through
//! `rawlab_gpu::Engine`, all decisions worth testing through `crate::state`.
//!
//! - `shell`: [`RawlabApp`], the toolbar, status bar, shortcuts and background job results.
//! - `develop`: the open photo: decoding, the preview, export, thumbnails of edits.
//! - `library`: the catalog: import, the grid, thumbnails, autosave of edits.

mod develop;
mod library;
mod shell;

pub use shell::RawlabApp;

use std::path::Path;

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
