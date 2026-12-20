//! Widgets and panels. They read and change [`crate::state::EditorState`] and the library
//! state and draw; they hold no image math and no GPU objects.
//!
//! `tests` drives the real panels headless with `egui_kittest`: it finds widgets by their
//! label, clicks and drags them, and checks the recipe that comes out.

mod calibration_panel;
mod collections;
mod compare;
mod crop_panel;
mod curve_editor;
mod develop_panel;
mod effects_panel;
mod export_dialog;
mod filmstrip;
mod grading_panel;
mod histogram;
mod history_panel;
mod import_dialog;
mod lens_panel;
mod library;
mod library_filter;
mod library_gate;
mod loupe;
mod masks_panel;
mod panels_menu;
mod photo_info;
mod settings_dialogs;
mod shortcuts;
mod slider_row;
mod smart_editor;
mod spots_panel;
mod view_bar;

pub use collections::collections_panel;
pub use compare::{CompareAction, PaneImage, compare_bar, compare_keys, compare_pane};
pub use develop_panel::{PanelPhoto, PanelResponse, PanelState, develop_panel};
pub use export_dialog::{ExportDialogAction, ExportDialogInfo, export_dialog};
pub use filmstrip::filmstrip;
pub use histogram::histogram_view;
pub use history_panel::{HistoryAction, history_panel};
pub use import_dialog::{ImportAction, import_window};
pub use library::{GridOutput, LibraryAction, confirm_remove, library_grid};
pub use library_filter::{filter_bar, sort_bar};
pub use library_gate::{LibraryChoice, library_gate, library_menu};
pub use loupe::{loupe_bar, loupe_keys};
pub use panels_menu::panels_menu;
pub use photo_info::{InfoAction, photo_info};
pub use settings_dialogs::{DialogResult, PresetAction, presets_section, settings_dialog};
pub use shortcuts::{capture_shortcut_key, shortcuts_window};
pub use smart_editor::{SmartEditorAnswer, smart_editor};
pub use view_bar::view_bar;

#[cfg(test)]
mod tests;
