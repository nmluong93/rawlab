//! Widgets and panels. They read and change [`crate::state::EditorState`] and draw; they hold
//! no image math and no GPU objects.

mod curve_editor;
mod develop_panel;
mod slider_row;

pub use develop_panel::{PanelResponse, PanelState, develop_panel};
