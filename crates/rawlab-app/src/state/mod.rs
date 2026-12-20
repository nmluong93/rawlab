//! Editor state and UI logic that does not draw anything, so it can be unit tested.
//!
//! - `auto`: Auto requests, running them and applying the result.
//! - `autosave`: when the open photo's edits are saved to the catalog.
//! - `card_import`: the import window: source, ticked photos, copy or add, destination.
//! - `settings_copy`: Copy / Paste, Sync and preset dialogs.
//! - `collections`: the Library's collections: which one shows, counts, names being typed.
//! - `smart_rules`: the smart collection editor: rule rows, their menus, saving.
//! - `keywords`: adding and removing keywords in the Library, and the filter's list.
//! - `preset_import`: Import Lightroom presets: names and the status line.
//! - `lightroom_catalog`: Import Lightroom catalog: the status line.
//! - `shortcuts`: the list of keyboard shortcuts.
//! - `slider`: the Develop controls and the recipe field each one edits.
//! - `editor`: the recipe being edited and its undo history.
//! - `crop_edit`: the Crop & Straighten tool.
//! - `curve_edit`: point curve editing.
//! - `export_dialog`: export dialog choices and messages.
//! - `keymap`: commands whose keys the user can change, and their keys.
//! - `panels`: which panels are shown, and how wide sliders are.
//! - `shortcut_edit`: changing those keys in the shortcuts window.
//! - `sidecar`: which photos Save metadata to files works on, and what it did.
//! - `backup`: the status line of a catalog backup.
//! - `batch_export`: export targets, file naming and batch progress.
//! - `files`: export naming, Open dialog formats, preview sizing.
//! - `launch`: command-line arguments and the smoke test.
//! - `library`: the module shown, the photo list and selection, catalog location, autosave.
//! - `library_filter`: star / flag marks and the Library filter.
//! - `library_sort`: the Library grid's sort order (several fields).
//! - `compare`: the Library compare view: which two photos it shows, its keys.
//! - `loupe`: the Library loupe: which photo it opens, auto-advance after a mark.
//! - `mask_edit`: the Masks tool (gradients, brush, mask sliders).
//! - `mask_refine`: a mask's Amount and its Luminance or Color range.
//! - `spot_edit`: the Spot Removal tool (placing, moving and sizing spots).
//! - `settings`: this computer's settings and which library to open at launch.
//! - `grid`: the Library grid's cell size and columns.
//! - `gate`: what to show while no library is open.
//! - `pending_saves`: edits handed to save workers that have not reported yet.
//! - `prefetch`: photos decoded ahead of time (the neighbours of the photo in Develop).
//! - `thumb_cache`: which grid thumbnails are loaded.
//! - `white_balance`: the white balance menu and its History labels.
//! - `view`: zoom, Before/After and the clipping overlay of the photo view.
//! - `histogram`: when to count the Develop histogram.
//! - `history`: History step labels, resuming a stored history, snapshot names.
//! - `lens`: what the Lens Corrections panel says about the profile in use.
//! - `profile_menu`: the camera Profile menu and the missing-profile note.

mod auto;
mod autosave;
mod backup;
mod batch_export;
mod card_import;
mod collections;
mod compare;
mod crop_edit;
mod curve_edit;
mod editor;
mod export_dialog;
mod files;
mod gate;
mod grid;
mod histogram;
mod history;
mod keymap;
mod keywords;
mod launch;
mod lens;
mod library;
mod library_filter;
mod library_sort;
mod lightroom_catalog;
mod loupe;
mod mask_edit;
mod mask_refine;
mod merge;
mod panels;
mod pending_saves;
mod prefetch;
mod preset_import;
mod profile_menu;
mod settings;
mod settings_copy;
mod shortcut_edit;
mod shortcuts;
mod sidecar;
mod slider;
mod smart_rules;
mod spot_edit;
mod tether;
mod thumb_cache;
mod view;
mod white_balance;

pub use auto::{AutoResult, AutoTarget, run_auto};
pub use autosave::{AUTOSAVE_RETRY, Autosave, UI_CATALOG_BUSY_WAIT};
pub use backup::{backup_status, next_backup};
pub use batch_export::{BatchProgress, ExportSource, naming_example, plan_targets};
pub use card_import::import_status;
pub use card_import::{Destination, ImportDialog, ImportMode, copy_fraction, copy_status};
pub use collections::{CollectionAction, CollectionDraft, collection_status};
pub use compare::{COMPARE_CACHE_CAPACITY, COMPARE_RENDER_SIDE, Compare};
pub use crop_edit::{
    Aspect, CropDrag, CropTool, Handle, apply_aspect, canvas_recipe, hit_handle, set_angle, thirds,
};
pub use curve_edit::{
    add_curve_point, curve_display, drag_move_begins_edit, move_curve_point, nearest_curve_point,
    remove_curve_point,
};
pub use editor::EditorState;
pub use export_dialog::{
    ResizeKind, batch_summary, can_start_export, dialog_stays_open, export_summary, set_resize,
};
pub use files::open_dialog_extensions;
pub use gate::{Gate, gate_text, taken_over_status};
pub use grid::{GRID_CELL, grid_columns};
pub use histogram::{HistogramKey, HistogramRequests};
pub use history::snapshot_name;
pub use keymap::{Command, KeyCombo, Keymap};
pub use keywords::{KeywordEdit, KeywordInput};
pub use launch::{LaunchArgs, smoke_test_done};
pub use lens::{lens_summary, picker_maker};
pub use library::{LibraryState, Module};
pub use library_filter::{FlagFilter, LibraryFilter, Mark, count_label, stars};
pub use library_sort::{LibrarySort, MAX_SORT_KEYS, SortField, SortKey};
pub use lightroom_catalog::catalog_import_status;
pub use loupe::{Loupe, advance_target};
pub use mask_edit::{
    BrushSettings, MaskDrag, MaskHandle, MaskMode, MaskParam, MaskTool, can_add_mask, hit_mask_handle,
    linear_from_drag, mask_handles, move_handle, new_mask, radial_from_drag, stroke_dabs, stroke_end,
};
pub use mask_refine::{RangeKind, RefineParam};
pub use merge::{MergeKind, focal_px, guarded, merge_sources, merge_status, merged_path};
pub use panels::{PanelLayout, PanelSide, SLIDER_LABEL_WIDTH, slider_width};
pub use pending_saves::{PendingSaves, SaveTicket};
pub use prefetch::Prefetch;
pub use preset_import::{plan_preset_import, preset_import_status};
pub use profile_menu::{missing_profile_note, profile_choices};
pub use settings::{
    Settings, Startup, legacy_library_folder, settings_file, startup, suggested_library_parent,
};
pub use settings_copy::{CopiedSettings, GroupChoice, SettingsDialog, new_preset, sync_status};
pub use shortcut_edit::ShortcutEditor;
pub use shortcuts::{SHORTCUTS, shortcut_areas};
pub use sidecar::{metadata_targets, sidecar_status};
pub use slider::{CurveChannel, GradeRange, HslChannel, Slider, is_widget_snap};
pub use smart_rules::{RuleField, SmartDraft, compare_label, matching_label, text_match_label};
pub use spot_edit::{SpotDrag, SpotTool, can_add_spot, drag_part, hit_spot, part_at};
pub use tether::{TETHER_POLL, TetherWatch};
pub use thumb_cache::{THUMB_CACHE_CAPACITY, ThumbCache, ThumbLoad};
pub use view::{ViewLayout, ViewState, Zoom, before_recipe, fit_inside, picture_point, view_point};
pub use white_balance::{wb_label, wb_step_label};

#[cfg(test)]
mod tests;
