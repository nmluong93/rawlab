//! The import window: pick a card or folder, tick photos on a preview grid, copy them into the
//! library (or add them where they are), and choose where copies go.

use std::path::PathBuf;

use rawlab_core::PhotoId;

use crate::state::{Destination, ImportDialog, ImportMode, ThumbCache, grid_columns};

/// What the user asked the import window to do.
#[derive(Debug, Clone, PartialEq)]
pub enum ImportAction {
    /// Read this card.
    Source(PathBuf),
    /// Pick a folder to read.
    ChooseSource,
    /// Pick the folder copies go to.
    ChooseDestination,
    Import,
    Close,
}

const CELL: (f32, f32) = (150.0, 150.0);
const PREVIEW: f32 = 120.0;

/// Draw the window. `previews` holds preview textures by photo index; the indexes on screen
/// without one are pushed to `wanted`.
pub fn import_window(
    ctx: &egui::Context,
    dialog: &mut ImportDialog,
    previews: &mut ThumbCache<egui::TextureHandle>,
    wanted: &mut Vec<usize>,
) -> Option<ImportAction> {
    let mut action = None;
    let modal = egui::Modal::new(egui::Id::unique("import-window")).show(ctx, |ui| {
        let size = ctx.content_rect().size();
        ui.set_width((size.x - 120.0).clamp(480.0, 1100.0));
        ui.heading("Import photos");
        ui.add_space(4.0);
        sources(ui, dialog, &mut action);
        ui.separator();
        ui.horizontal(|ui| {
            ui.radio_value(&mut dialog.mode, ImportMode::Copy, "Copy into the library")
                .on_hover_text("Each photo is copied and checked; the card is only read");
            ui.radio_value(&mut dialog.mode, ImportMode::Add, "Add where they are")
                .on_hover_text("No copy: the photos stay on this drive and are missing when it is unplugged");
        });
        if dialog.mode == ImportMode::Copy {
            ui.horizontal(|ui| {
                ui.label("Copy to:");
                let by_date = dialog.destination == Destination::ByDate;
                if ui.radio(by_date, "Library › Photos › year › date").clicked() {
                    dialog.destination = Destination::ByDate;
                }
                let label = match &dialog.destination {
                    Destination::Folder(f) => f.display().to_string(),
                    Destination::ByDate => "Another folder...".into(),
                };
                if ui.radio(!by_date, label).clicked() {
                    action = Some(ImportAction::ChooseDestination);
                }
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            let ready = !dialog.scanning && !dialog.photos.is_empty();
            if ui.add_enabled(ready, egui::Button::new("Select all")).clicked() {
                dialog.tick_all(true);
            }
            if ui.add_enabled(ready, egui::Button::new("Select none")).clicked() {
                dialog.tick_all(false);
            }
            if dialog.scanning {
                ui.spinner();
            }
        });
        let grid_height = (size.y - 340.0).clamp(160.0, 640.0);
        ui.allocate_ui(egui::vec2(ui.available_width(), grid_height), |ui| {
            grid(ui, dialog, previews, wanted)
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(dialog.summary());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let verb = match dialog.mode {
                    ImportMode::Copy => "Copy and import",
                    ImportMode::Add => "Add to library",
                };
                if ui
                    .add_enabled(dialog.can_import(), egui::Button::new(verb))
                    .clicked()
                {
                    action = Some(ImportAction::Import);
                }
                if ui.button("Cancel").clicked() {
                    action = Some(ImportAction::Close);
                }
            });
        });
    });
    if modal.should_close() && action.is_none() {
        action = Some(ImportAction::Close);
    }
    action
}

fn sources(ui: &mut egui::Ui, dialog: &ImportDialog, action: &mut Option<ImportAction>) {
    ui.horizontal_wrapped(|ui| {
        ui.label("From card:");
        for card in &dialog.cards {
            let name = card
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| card.display().to_string());
            let shown = dialog.source.as_ref() == Some(card);
            if ui
                .selectable_label(shown, name)
                .on_hover_text(card.display().to_string())
                .clicked()
            {
                *action = Some(ImportAction::Source(card.clone()));
            }
        }
        if dialog.cards.is_empty() {
            ui.weak("No camera card found.");
        }
        if ui.button("Choose folder...").clicked() {
            *action = Some(ImportAction::ChooseSource);
        }
        if let Some(source) = dialog.source.as_ref().filter(|s| !dialog.cards.contains(s)) {
            ui.label(source.display().to_string());
        }
    });
}

fn grid(
    ui: &mut egui::Ui,
    dialog: &mut ImportDialog,
    previews: &mut ThumbCache<egui::TextureHandle>,
    wanted: &mut Vec<usize>,
) {
    let columns = grid_columns(ui.available_width(), CELL.0);
    let rows = dialog.photos.len().div_ceil(columns);
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, CELL.1, rows, |ui, visible| {
            for row in visible {
                ui.horizontal(|ui| {
                    for i in (row * columns)..((row + 1) * columns).min(dialog.photos.len()) {
                        cell(ui, dialog, i, previews, wanted);
                    }
                });
            }
        });
}

fn cell(
    ui: &mut egui::Ui,
    dialog: &mut ImportDialog,
    i: usize,
    previews: &mut ThumbCache<egui::TextureHandle>,
    wanted: &mut Vec<usize>,
) {
    let photo = &dialog.photos[i];
    let known = photo.already_imported;
    let name = photo
        .photo
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let has_preview = photo.thumbnail.is_some();
    ui.allocate_ui(egui::vec2(CELL.0, CELL.1), |ui| {
        ui.set_width(CELL.0);
        ui.vertical_centered(|ui| {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(PREVIEW, PREVIEW), egui::Sense::click());
            let tint = if known {
                egui::Color32::from_white_alpha(70)
            } else {
                egui::Color32::WHITE
            };
            match has_preview.then(|| previews.get(PhotoId(i as i64))).flatten() {
                Some(tex) => {
                    let [w, h] = tex.resolution().map(|v| v.max(1) as f32);
                    let scale = (PREVIEW / w).min(PREVIEW / h);
                    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(w * scale, h * scale));
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    ui.painter().image(tex.id(), r, uv, tint);
                }
                None => {
                    if has_preview {
                        wanted.push(i);
                    }
                    ui.painter()
                        .rect_filled(rect.shrink(8.0), 4.0, ui.visuals().faint_bg_color);
                }
            }
            let mut ticked = dialog.is_ticked(i);
            let label = if known {
                format!("{name} (in library)")
            } else {
                name
            };
            let checkbox = ui.add_enabled(!known, egui::Checkbox::new(&mut ticked, label));
            if checkbox.changed() || (response.clicked() && !known) {
                let on = if checkbox.changed() {
                    ticked
                } else {
                    !dialog.is_ticked(i)
                };
                dialog.set_ticked(i, on);
            }
        });
    });
}
