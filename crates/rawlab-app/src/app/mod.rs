//! The window shell and the two modules it switches between. All image work goes through
//! `rawlab_gpu::Engine`, all decisions worth testing through `crate::state`.
//!
//! - `shell`: [`RawlabApp`], the toolbar, status bar, shortcuts and background job results.
//! - `develop`: the open photo: decoding, the preview, export, thumbnails of edits.
//! - `library`: the catalog: import, the grid, opening and removing photos.
//! - `card_import`: the import window: read a card, copy photos into the library.
//! - `library_folder`: which library is open: launch, open, create, close, its lock.
//! - `thumbnails`: grid thumbnails, loaded for display and stored after edits.
//! - `save`: autosave of edits, with retries while the catalog is busy.
//! - `tests`: the whole app driven headless on a GPU with `egui_kittest`.
//! - `auto`: Auto requests, run on a worker and applied to the open photo.

mod auto;
mod card_import;
mod develop;
mod library;
mod library_folder;
mod save;
mod shell;
mod thumbnails;

#[cfg(test)]
mod tests;

pub use shell::RawlabApp;

use std::path::Path;

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
