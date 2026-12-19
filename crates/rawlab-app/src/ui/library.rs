//! The Library module's widgets: the thumbnail grid, the photo info panel and the remove
//! confirmation.

use rawlab_core::{CatalogPhoto, ColorLabel, Flag, PhotoId};

use super::library_filter::{label_color, label_key, mark_row};
use crate::state::{GRID_CELL, KeywordEdit, LibraryState, Mark, ThumbCache, grid_columns, stars};

/// What the user did in the info panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoAction {
    Mark(Mark),
    Keywords(KeywordEdit),
}

/// What the user did in the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryAction {
    Select(PhotoId),
    /// Cmd+click: add to or take out of the selection.
    Toggle(PhotoId),
    /// Shift+click: select the range up to this photo.
    Extend(PhotoId),
    /// Cmd+A.
    SelectAll,
    Open(PhotoId),
    /// E, or the context menu: show this photo large in the loupe.
    Loupe(PhotoId),
    /// C, or the context menu: compare this photo (with the selection, or the next photo).
    Compare(PhotoId),
    /// Esc or E in the loupe, Esc or C in the compare view: back to the grid.
    Grid,
    Remove(PhotoId),
    /// A mark from the context menu: the photo joins the selection if it is not in it, then
    /// the mark goes to the selection.
    Mark(PhotoId, Mark),
}

/// The grid's result: an action, and the thumbnails on screen that are not loaded.
pub struct GridOutput {
    pub action: Option<LibraryAction>,
    pub want_thumbs: Vec<PhotoId>,
}

const THUMB_BOX: f32 = 160.0;

/// The thumbnail grid. Only the rows on screen are laid out. Click selects, double-click or
/// Enter opens in Develop, arrow keys move the selection (when `keys` is true), right-click
/// offers removal.
pub fn library_grid(
    ui: &mut egui::Ui,
    library: &LibraryState,
    thumbs: &mut ThumbCache<egui::TextureHandle>,
    keys: bool,
) -> GridOutput {
    let photos = library.photos();
    let columns = grid_columns(ui.available_width(), GRID_CELL.0);
    let rows = photos.len().div_ceil(columns);
    let mut out = GridOutput {
        action: keys.then(|| keyboard(ui, library, columns)).flatten(),
        want_thumbs: Vec::new(),
    };
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show_rows(ui, GRID_CELL.1, rows, |ui, visible| {
            for row in visible {
                ui.horizontal(|ui| {
                    for photo in photos.iter().skip(row * columns).take(columns) {
                        let missing = library.is_missing(photo.id);
                        let selected = library.is_selected(photo.id);
                        if let Some(a) = cell(ui, photo, selected, missing, thumbs, &mut out.want_thumbs) {
                            out.action = Some(a);
                        }
                    }
                });
            }
        });
    out
}

fn keyboard(ui: &egui::Ui, library: &LibraryState, columns: usize) -> Option<LibraryAction> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    let selected = library.selected();
    if ui.input_mut(|i| {
        i.consume_shortcut(&egui::KeyboardShortcut::new(
            egui::Modifiers::COMMAND,
            egui::Key::A,
        ))
    }) {
        return Some(LibraryAction::SelectAll);
    }
    let step = ui.input(|i| {
        use egui::Key;
        let cols = columns as isize;
        [
            (Key::ArrowRight, 1),
            (Key::ArrowLeft, -1),
            (Key::ArrowDown, cols),
            (Key::ArrowUp, -cols),
        ]
        .into_iter()
        .find(|(k, _)| i.key_pressed(*k))
        .map(|(_, s)| s)
    });
    if let Some(step) = step {
        return library.neighbor(selected, step).map(LibraryAction::Select);
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    selected.filter(|_| enter).map(LibraryAction::Open)
}

fn cell(
    ui: &mut egui::Ui,
    photo: &CatalogPhoto,
    selected: bool,
    missing: bool,
    thumbs: &mut ThumbCache<egui::TextureHandle>,
    want: &mut Vec<PhotoId>,
) -> Option<LibraryAction> {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(GRID_CELL.0, GRID_CELL.1), egui::Sense::click());
    let visuals = ui.visuals();
    let painter = ui.painter_at(rect);
    let frame = rect.shrink(4.0);
    let fill = if selected {
        visuals.selection.bg_fill
    } else if response.hovered() {
        visuals.widgets.hovered.bg_fill
    } else {
        visuals.faint_bg_color
    };
    painter.rect_filled(frame, 4.0, fill);

    let thumb_area = egui::Rect::from_center_size(
        egui::pos2(frame.center().x, frame.top() + 8.0 + THUMB_BOX / 2.0),
        egui::vec2(THUMB_BOX, THUMB_BOX),
    );
    let texture = photo.has_thumbnail.then(|| thumbs.get(photo.id)).flatten();
    match texture {
        Some(tex) => {
            let [w, h] = tex.resolution().map(|v| v.max(1) as f32);
            let scale = (THUMB_BOX / w).min(THUMB_BOX / h);
            let r = egui::Rect::from_center_size(thumb_area.center(), egui::vec2(w * scale, h * scale));
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(tex.id(), r, uv, egui::Color32::WHITE);
        }
        None => {
            if photo.has_thumbnail {
                want.push(photo.id);
            }
            painter.text(
                thumb_area.center(),
                egui::Align2::CENTER_CENTER,
                if photo.has_thumbnail { "" } else { "No preview" },
                egui::FontId::proportional(12.0),
                visuals.weak_text_color(),
            );
        }
    }

    if photo.flag == Flag::Reject {
        painter.rect_filled(thumb_area, 0.0, egui::Color32::from_black_alpha(150));
    }
    if let Some(color) = label_color(photo.label) {
        let bar = egui::Rect::from_min_max(
            egui::pos2(thumb_area.left(), thumb_area.bottom() - 4.0),
            thumb_area.right_bottom(),
        );
        painter.rect_filled(bar, 0.0, color);
    }
    let marks = egui::FontId::proportional(13.0);
    painter.text(
        frame.left_top() + egui::vec2(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        stars(photo.rating),
        marks.clone(),
        egui::Color32::from_rgb(240, 200, 80),
    );
    let flag = match photo.flag {
        Flag::Pick => Some(("⚑", egui::Color32::WHITE)),
        Flag::Reject => Some(("✖", visuals.error_fg_color)),
        Flag::Unflagged => None,
    };
    if let Some((text, color)) = flag {
        painter.text(
            frame.right_top() + egui::vec2(-6.0, 4.0),
            egui::Align2::RIGHT_TOP,
            text,
            marks,
            color,
        );
    }

    let mut name = photo.file_name.clone();
    if photo.edited {
        name.push_str("  ✏");
    }
    let text_color = if missing {
        visuals.error_fg_color
    } else {
        visuals.text_color()
    };
    painter.text(
        egui::pos2(frame.center().x, frame.bottom() - 6.0),
        egui::Align2::CENTER_BOTTOM,
        if missing {
            format!("{name} (missing)")
        } else {
            name
        },
        egui::FontId::proportional(12.0),
        text_color,
    );

    let mut action = None;
    if response.clicked() {
        let m = ui.input(|i| i.modifiers);
        action = Some(if m.command {
            LibraryAction::Toggle(photo.id)
        } else if m.shift {
            LibraryAction::Extend(photo.id)
        } else {
            LibraryAction::Select(photo.id)
        });
    }
    if response.double_clicked() {
        action = Some(LibraryAction::Open(photo.id));
    }
    let response = response.on_hover_text(photo.path.display().to_string());
    response.context_menu(|ui| {
        if ui.button("Open in Develop").clicked() {
            action = Some(LibraryAction::Open(photo.id));
            ui.close();
        }
        if ui.button("Show in Loupe (E)").clicked() {
            action = Some(LibraryAction::Loupe(photo.id));
            ui.close();
        }
        if ui.button("Compare (C)").clicked() {
            action = Some(LibraryAction::Compare(photo.id));
            ui.close();
        }
        ui.separator();
        for (text, mark) in [
            ("Pick (P)", Mark::Flag(Flag::Pick)),
            ("Reject (X)", Mark::Flag(Flag::Reject)),
            ("Unflag (U)", Mark::Flag(Flag::Unflagged)),
        ] {
            if ui.button(text).clicked() {
                action = Some(LibraryAction::Mark(photo.id, mark));
                ui.close();
            }
        }
        ui.menu_button("Color label", |ui| {
            for l in ColorLabel::LABELS.into_iter().chain([ColorLabel::None]) {
                let text = match label_key(l) {
                    Some(k) => format!("{} ({k})", l.name()),
                    None => l.name().to_string(),
                };
                if ui.button(text).clicked() {
                    action = Some(LibraryAction::Mark(photo.id, Mark::Label(l)));
                    ui.close();
                }
            }
        });
        ui.separator();
        if ui.button("Remove from catalog...").clicked() {
            action = Some(LibraryAction::Remove(photo.id));
            ui.close();
        }
    });
    action
}

/// The info panel for the active photo. Marks and keyword changes apply to the `targets`
/// selected photos; `keyword_input` holds the keywords being typed.
pub fn photo_info(
    ui: &mut egui::Ui,
    photo: Option<&CatalogPhoto>,
    missing: bool,
    keyword_input: &mut String,
    targets: usize,
) -> Option<InfoAction> {
    ui.heading("Info");
    ui.add_space(4.0);
    let Some(p) = photo else {
        ui.label("Select a photo. Double-click opens it in Develop.");
        return None;
    };
    let mut action = mark_row(ui, p.rating, p.flag, p.label).map(InfoAction::Mark);
    ui.add_space(4.0);
    egui::Grid::new("photo-info")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            let none = "—".to_string();
            let rows = [
                ("File", p.file_name.clone()),
                ("Captured", p.captured.clone().unwrap_or_else(|| none.clone())),
                ("Camera", p.camera.clone().unwrap_or_else(|| none.clone())),
                ("Lens", p.lens.clone().unwrap_or_else(|| none.clone())),
                ("Edits", if p.edited { "Edited" } else { "None" }.to_string()),
            ];
            for (k, v) in rows {
                ui.label(k);
                ui.label(v);
                ui.end_row();
            }
        });
    ui.add_space(6.0);
    ui.label(egui::RichText::new(p.path.display().to_string()).small().weak());
    if missing {
        ui.colored_label(ui.visuals().error_fg_color, "The original file is missing.");
    }
    ui.add_space(8.0);
    if let Some(edit) = keyword_section(ui, &p.keywords, keyword_input, targets) {
        action = Some(InfoAction::Keywords(edit));
    }
    action
}

/// The active photo's keywords, each with a button that removes it, and a field to add more
/// (separated by commas).
fn keyword_section(
    ui: &mut egui::Ui,
    keywords: &[String],
    input: &mut String,
    targets: usize,
) -> Option<KeywordEdit> {
    let mut edit = None;
    let label = ui.strong("Keywords");
    let photos = if targets > 1 {
        format!("the {targets} selected photos")
    } else {
        "this photo".to_string()
    };
    ui.horizontal_wrapped(|ui| {
        if keywords.is_empty() {
            ui.weak("None");
        }
        for k in keywords {
            let button = ui.button(format!("{k} ✖"));
            // Read out as words, not as the ✖ symbol.
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove {k}")));
            if button
                .on_hover_text(format!("Remove \"{k}\" from {photos}"))
                .clicked()
            {
                edit = Some(KeywordEdit::Remove(k.clone()));
            }
        }
    });
    ui.horizontal(|ui| {
        let field = ui
            .add(
                egui::TextEdit::singleline(input)
                    .hint_text("Add keywords, separated by commas")
                    .desired_width(180.0),
            )
            .labelled_by(label.id);
        let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let names = rawlab_core::catalog::parse_keywords(input);
        let add = ui
            .add_enabled(!names.is_empty(), egui::Button::new("Add"))
            .on_hover_text(format!("Add to {photos}"))
            .clicked();
        if (add || entered) && !names.is_empty() {
            edit = Some(KeywordEdit::Add(names));
            input.clear();
        }
    });
    edit
}

/// Ask before removing a photo from the catalog. `Some(true)`: remove, `Some(false)`: cancel,
/// `None`: still asking.
pub fn confirm_remove(ctx: &egui::Context, file_name: &str) -> Option<bool> {
    let mut answer = None;
    let modal = egui::Modal::new(egui::Id::unique("confirm-remove")).show(ctx, |ui| {
        ui.heading("Remove from catalog?");
        ui.label(format!(
            "{file_name} and its edits are removed from the catalog. The original file stays on disk."
        ));
        ui.horizontal(|ui| {
            if ui.button("Remove").clicked() {
                answer = Some(true);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(false);
            }
        });
    });
    if modal.should_close() && answer.is_none() {
        answer = Some(false);
    }
    answer
}
