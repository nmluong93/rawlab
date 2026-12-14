//! Widgets and panels. They read and change [`crate::state::EditorState`] and the library
//! state and draw; they hold no image math and no GPU objects.

mod curve_editor;
mod develop_panel;
mod export_dialog;
mod lens_panel;
mod library;
mod library_gate;
mod slider_row;

pub use develop_panel::{PanelResponse, PanelState, develop_panel};
pub use export_dialog::export_dialog;
pub use library::{LibraryAction, confirm_remove, library_grid, photo_info};
pub use library_gate::{LibraryChoice, library_gate, library_menu};
