//! The Library info panel: facts about the active photo, its marks and its keywords.

use rawlab_core::CatalogPhoto;

use super::library_filter::mark_row;
use crate::state::{KeywordEdit, Mark};

/// What the user did in the info panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoAction {
    Mark(Mark),
    Keywords(KeywordEdit),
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
                (
                    "Version",
                    p.copy
                        .as_ref()
                        .map_or("Original".to_string(), |(_, n)| format!("Virtual copy: {n}")),
                ),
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
