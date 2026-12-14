//! Widgets and panels. They read and change [`crate::state::EditorState`] and the library
//! state and draw; they hold no image math and no GPU objects.

mod crop_panel;
mod curve_editor;
mod develop_panel;
mod export_dialog;
mod histogram;
mod lens_panel;
mod library;
mod slider_row;
mod view_bar;

pub use develop_panel::{PanelResponse, PanelState, develop_panel};
pub use export_dialog::export_dialog;
pub use histogram::histogram_view;
pub use library::{LibraryAction, confirm_remove, library_grid, photo_info};
pub use view_bar::view_bar;
