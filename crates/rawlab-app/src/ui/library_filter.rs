//! The Library filter bar and the rating / flag / color label controls of the info panel.

use rawlab_core::{ColorLabel, Flag, MAX_RATING};

use crate::state::{FlagFilter, LibraryFilter, Mark};

/// The filter bar above the grid. Returns the new filter when the user changed it.
/// `keywords` lists the catalog's keywords (with photo counts) for the keyword filter.
pub fn filter_bar(
    ui: &mut egui::Ui,
    current: &LibraryFilter,
    keywords: &[(String, usize)],
) -> Option<LibraryFilter> {
    let mut f = current.clone();
    ui.horizontal(|ui| {
        ui.label("Filter:");
        let _ = egui::ComboBox::from_id_salt("filter-rating")
            .selected_text(rating_label(f.min_rating))
            .show_ui(ui, |ui| {
                for r in 0..=MAX_RATING {
                    ui.selectable_value(&mut f.min_rating, r, rating_label(r));
                }
            })
            .response
            .accessible_name("Rating filter");
        let _ = egui::ComboBox::from_id_salt("filter-flag")
            .selected_text(f.flag.label())
            .show_ui(ui, |ui| {
                for flag in FlagFilter::ALL {
                    ui.selectable_value(&mut f.flag, flag, flag.label());
                }
            })
            .response
            .accessible_name("Flag filter");
        let _ = egui::ComboBox::from_id_salt("filter-label")
            .selected_text(label_filter_text(f.label))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut f.label, None, label_filter_text(None));
                for l in ColorLabel::LABELS.into_iter().chain([ColorLabel::None]) {
                    ui.selectable_value(&mut f.label, Some(l), label_filter_text(Some(l)));
                }
            })
            .response
            .accessible_name("Label filter");
        if !keywords.is_empty() || f.keyword.is_some() {
            let _ = egui::ComboBox::from_id_salt("filter-keyword")
                .selected_text(f.keyword.as_deref().unwrap_or("Any keyword"))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut f.keyword, None, "Any keyword");
                    for (k, n) in keywords {
                        ui.selectable_value(&mut f.keyword, Some(k.clone()), format!("{k} ({n})"));
                    }
                })
                .response
                .accessible_name("Keyword filter");
        }
        ui.checkbox(&mut f.edited_only, "Edited");
        let search = ui.add(
            egui::TextEdit::singleline(&mut f.text)
                .hint_text("File name or keyword")
                .desired_width(160.0),
        );
        let _ = search.accessible_name("Search");
        if ui
            .add_enabled(f.is_active(), egui::Button::new("Clear"))
            .on_hover_text("Show every photo")
            .clicked()
        {
            f = LibraryFilter::default();
        }
    });
    (f != *current).then_some(f)
}

fn label_filter_text(label: Option<ColorLabel>) -> &'static str {
    match label {
        None => "Any label",
        Some(ColorLabel::None) => "No label",
        Some(l) => l.name(),
    }
}

/// The color a label is drawn in; `None` for no label.
pub fn label_color(label: ColorLabel) -> Option<egui::Color32> {
    use egui::Color32;
    match label {
        ColorLabel::None => None,
        ColorLabel::Red => Some(Color32::from_rgb(224, 72, 72)),
        ColorLabel::Yellow => Some(Color32::from_rgb(232, 200, 64)),
        ColorLabel::Green => Some(Color32::from_rgb(88, 184, 88)),
        ColorLabel::Blue => Some(Color32::from_rgb(72, 128, 232)),
        ColorLabel::Purple => Some(Color32::from_rgb(168, 96, 216)),
    }
}

/// The key that switches a label, if it has one (purple has none).
pub fn label_key(label: ColorLabel) -> Option<char> {
    ColorLabel::LABELS
        .iter()
        .position(|&l| l == label)
        .filter(|&i| i < 4)
        .map(|i| (b'6' + i as u8) as char)
}

fn rating_label(r: u8) -> String {
    match r {
        0 => "Any rating".into(),
        5 => "★★★★★".into(),
        r => format!("{} and up", "★".repeat(r as usize)),
    }
}

/// Clickable stars, flag buttons and color labels for the active photo; clicking what is set
/// clears it.
pub fn mark_row(ui: &mut egui::Ui, rating: u8, flag: Flag, label: ColorLabel) -> Option<Mark> {
    let mut mark = None;
    ui.horizontal(|ui| {
        for r in 1..=MAX_RATING {
            let star = if r <= rating { "★" } else { "☆" };
            if ui
                .add(egui::Button::new(star).frame(false))
                .on_hover_text(format!("{r} star{} ({r})", if r == 1 { "" } else { "s" }))
                .clicked()
            {
                mark = Some(Mark::rating_click(rating, r));
            }
        }
        ui.separator();
        for (f, text, tip) in [
            (Flag::Pick, "⚑ Pick", "Flag as pick (P)"),
            (Flag::Reject, "✖ Reject", "Flag as reject (X)"),
        ] {
            if ui
                .add(egui::Button::selectable(flag == f, text))
                .on_hover_text(tip)
                .clicked()
            {
                mark = Some(Mark::flag_click(flag, f));
            }
        }
    });
    ui.horizontal(|ui| {
        ui.label("Label:");
        for l in ColorLabel::LABELS {
            if label_swatch(ui, l, label == l).clicked() {
                mark = Some(Mark::label_click(label, l));
            }
        }
    });
    mark
}

/// A clickable color square for a label, outlined when set.
fn label_swatch(ui: &mut egui::Ui, label: ColorLabel, set: bool) -> egui::Response {
    let size = egui::vec2(16.0, 16.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = label.name();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, set, name));
    if let Some(color) = label_color(label) {
        let painter = ui.painter();
        painter.rect_filled(rect.shrink(2.0), 3.0, color);
        if set {
            painter.rect_stroke(
                rect,
                3.0,
                egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
                egui::StrokeKind::Inside,
            );
        }
    }
    let tip = match label_key(label) {
        Some(k) => format!("{name} label ({k})"),
        None => format!("{name} label"),
    };
    response.on_hover_text(tip)
}
