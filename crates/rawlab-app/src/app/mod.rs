//! The window shell and the two modules it switches between. All image work goes through
//! `rawlab_gpu::Engine`, all decisions worth testing through `crate::state`.
//!
//! - `shell`: [`RawlabApp`], its modules and background job results.
//! - `toolbar`: the toolbar and the status bar.
//! - `develop`: the open photo: decoding, the preview, thumbnails of edits.
//! - `export`: JPEG export of one photo or a batch, and export presets.
//! - `view`: the photo view: rendering the preview, zoom and pan, Before/After.
//! - `histogram`: counting the Develop histogram in the background.
//! - `crop`: the Crop & Straighten overlay, its keys and Auto straighten.
//! - `history`: the History and Snapshots panel, and storing the history.
//! - `keys`: keyboard shortcuts.
//! - `library`: the catalog: import, the grid, opening and removing photos.
//! - `loupe`: the Library loupe and switching to it with E.
//! - `collections`: the Collections panel stored in the catalog.
//! - `masks`: the Masks tool on the photo (gradients, brush, outlines).
//! - `marks`: star ratings and pick / reject flags.
//! - `lightroom_catalog`: Import Lightroom catalog, on a worker.
//! - `card_import`: the import window: read a card, copy photos into the library.
//! - `sidecars`: Save metadata to files (XMP sidecars beside the originals).
//! - `backup`: catalog backups, when a library opens and from the File menu.
//! - `library_folder`: which library is open: launch, open, create, close, its lock.
//! - `thumbnails`: grid thumbnails, loaded for display and stored after edits.
//! - `settings`: Copy / Paste, Sync and presets.
//! - `profiles`: the library's DCP camera profiles.
//! - `white_balance`: the white balance eyedropper.
//! - `save`: autosave of edits, with retries while the catalog is busy.
//! - `tests`: the whole app driven headless on a GPU with `egui_kittest`.
//! - `auto`: Auto requests, run on a worker and applied to the open photo.

mod ai_masks;
mod auto;
mod backup;
mod card_import;
mod collections;
mod compare;
mod crop;
mod develop;
mod export;
mod histogram;
mod history;
mod keys;
mod library;
mod library_folder;
mod lightroom_catalog;
mod loupe;
mod marks;
mod masks;
mod merge;
mod profiles;
mod save;
mod settings;
mod shell;
mod sidecars;
mod spots;
mod tether;
mod thumbnails;
mod toolbar;
mod view;
mod white_balance;

#[cfg(test)]
mod soak_tests;
#[cfg(test)]
mod tests;

pub use shell::RawlabApp;

use std::path::Path;

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
