//! Editor state and UI logic that does not draw anything, so it can be unit tested.
//!
//! - `slider`: the Develop controls and the recipe field each one edits.
//! - `editor`: the recipe being edited and its undo history.
//! - `curve_edit`: point curve editing.
//! - `files`: export naming, Open dialog formats, preview sizing.

mod curve_edit;
mod editor;
mod files;
mod slider;

pub use curve_edit::{
    add_curve_point, curve_display, move_curve_point, nearest_curve_point, remove_curve_point,
};
pub use editor::EditorState;
pub use files::{default_export_path, open_dialog_extensions, preview_size};
pub use slider::{CurveChannel, HslChannel, Slider};

#[cfg(test)]
mod tests;
