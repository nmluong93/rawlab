//! The Library filter bar and the rating / flag controls of the info panel.

use rawlab_core::{Flag, MAX_RATING};

use crate::state::{FlagFilter, LibraryFilter, Mark};

/// The filter bar above the grid. Returns the new filter when the user changed it.
pub fn filter_bar(ui: &mut egui::Ui, current: &LibraryFilter) -> Option<LibraryFilter> {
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
        ui.checkbox(&mut f.edited_only, "Edited");
        ui.add(
            egui::TextEdit::singleline(&mut f.text)
                .hint_text("File name")
                .desired_width(140.0),
        );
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

fn rating_label(r: u8) -> String {
    match r {
        0 => "Any rating".into(),
        5 => "★★★★★".into(),
        r => format!("{} and up", "★".repeat(r as usize)),
    }
}

/// Clickable stars and flag buttons for the active photo; clicking what is set clears it.
pub fn mark_row(ui: &mut egui::Ui, rating: u8, flag: Flag) -> Option<Mark> {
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
    mark
}
