//! Editor state and UI logic that does not draw anything, so it can be unit tested.
//!
//! - `auto`: Auto requests, running them and applying the result.
//! - `card_import`: the import window: source, ticked photos, copy or add, destination.
//! - `slider`: the Develop controls and the recipe field each one edits.
//! - `editor`: the recipe being edited and its undo history.
//! - `curve_edit`: point curve editing.
//! - `export_dialog`: export dialog choices and messages.
//! - `files`: export naming, Open dialog formats, preview sizing.
//! - `launch`: command-line arguments and the smoke test.
//! - `library`: the module shown, the photo list and selection, catalog location, autosave.
//! - `settings`: this computer's settings and which library to open at launch.
//! - `gate`: what to show while no library is open.
//! - `pending_saves`: edits handed to save workers that have not reported yet.
//! - `thumb_cache`: which grid thumbnails are loaded.
//! - `lens`: what the Lens Corrections panel says about the profile in use.

mod auto;
mod card_import;
mod curve_edit;
mod editor;
mod export_dialog;
mod files;
mod gate;
mod launch;
mod lens;
mod library;
mod pending_saves;
mod settings;
mod slider;
mod thumb_cache;

pub use auto::{AutoResult, AutoTarget, run_auto};
pub use card_import::{Destination, ImportDialog, ImportMode, copy_fraction, copy_status};
pub use curve_edit::{
    add_curve_point, curve_display, drag_move_begins_edit, move_curve_point, nearest_curve_point,
    remove_curve_point,
};
pub use editor::EditorState;
pub use export_dialog::{
    ResizeKind, can_start_export, dialog_stays_open, export_status, export_summary, set_resize,
};
pub use files::{default_export_path, open_dialog_extensions, preview_size};
pub use gate::{Gate, gate_text, taken_over_status};
pub use launch::{LaunchArgs, smoke_test_done};
pub use lens::{lens_summary, picker_maker};
pub use library::{
    AUTOSAVE_RETRY, Autosave, GRID_CELL, LibraryState, Module, UI_CATALOG_BUSY_WAIT, grid_columns,
    import_status,
};
pub use pending_saves::{PendingSaves, SaveTicket};
pub use settings::{
    Settings, Startup, legacy_library_folder, settings_file, startup, suggested_library_parent,
};
pub use slider::{CurveChannel, HslChannel, Slider};
pub use thumb_cache::{THUMB_CACHE_CAPACITY, ThumbCache, ThumbLoad};

#[cfg(test)]
mod tests;
