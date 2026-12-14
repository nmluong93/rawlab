//! Widgets and panels. They read and change [`crate::state::EditorState`] and the library
//! state and draw; they hold no image math and no GPU objects.

mod crop_panel;
mod curve_editor;
mod develop_panel;
mod export_dialog;
mod filmstrip;
mod histogram;
mod history_panel;
mod lens_panel;
mod library;
mod library_filter;
mod masks_panel;
mod settings_dialogs;
mod shortcuts;
mod slider_row;
mod view_bar;

pub use develop_panel::{PanelResponse, PanelState, develop_panel};
pub use export_dialog::{ExportDialogAction, ExportDialogInfo, export_dialog};
pub use filmstrip::filmstrip;
pub use histogram::histogram_view;
pub use history_panel::{HistoryAction, history_panel};
pub use library::{LibraryAction, confirm_remove, library_grid, photo_info};
pub use library_filter::filter_bar;
pub use settings_dialogs::{DialogResult, PresetAction, presets_section, settings_dialog};
pub use shortcuts::shortcuts_window;
pub use view_bar::view_bar;
