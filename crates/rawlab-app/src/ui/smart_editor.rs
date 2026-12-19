//! The smart collection editor: a name, how the rules combine, and one row per rule.

use rawlab_core::catalog::{Compare, Matching, Rule, TextMatch};
use rawlab_core::{ColorLabel, Flag, MAX_RATING};

use crate::state::{RuleField, SmartDraft, compare_label, matching_label, text_match_label};

/// What the user did in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartEditorAnswer {
    Save,
    Cancel,
}

/// The editor's contents (the app shows them in a window).
pub fn smart_editor(ui: &mut egui::Ui, draft: &mut SmartDraft) -> Option<SmartEditorAnswer> {
    let mut answer = None;
    if draft.editing.is_none() {
        ui.horizontal(|ui| {
            let label = ui.label("Name");
            ui.add(egui::TextEdit::singleline(&mut draft.name).desired_width(200.0))
                .labelled_by(label.id);
        });
    } else {
        ui.strong(&draft.name);
    }
    ui.horizontal(|ui| {
        let label = ui.label("Photos that match");
        egui::ComboBox::from_id_salt("smart-matching")
            .selected_text(matching_label(draft.rules.matching))
            .show_ui(ui, |ui| {
                for m in [Matching::All, Matching::Any, Matching::None] {
                    ui.selectable_value(&mut draft.rules.matching, m, matching_label(m));
                }
            })
            .response
            .labelled_by(label.id);
    });
    let mut remove = None;
    for i in 0..draft.rules.rules.len() {
        ui.horizontal(|ui| {
            let mut field = RuleField::of(&draft.rules.rules[i]);
            let n = i + 1;
            let _ = egui::ComboBox::from_id_salt(("smart-field", i))
                .selected_text(field.label())
                .show_ui(ui, |ui| {
                    for f in RuleField::ALL {
                        ui.selectable_value(&mut field, f, f.label());
                    }
                })
                .response
                .accessible_name(format!("Rule {n} field"));
            draft.set_field(i, field);
            rule_values(ui, &mut draft.rules.rules[i], i);
            let button = ui.button("✖").on_hover_text("Remove this rule");
            button.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Remove rule {n}"))
            });
            if button.clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        draft.remove_rule(i);
    }
    if ui.button("Add rule").clicked() {
        draft.add_rule();
    }
    ui.separator();
    let problem = draft.problem();
    if let Some(p) = &problem {
        ui.weak(p);
    }
    ui.horizontal(|ui| {
        if ui
            .add_enabled(problem.is_none(), egui::Button::new("Save"))
            .clicked()
        {
            answer = Some(SmartEditorAnswer::Save);
        }
        if ui.button("Cancel").clicked() {
            answer = Some(SmartEditorAnswer::Cancel);
        }
    });
    answer
}

/// The comparison and value widgets of rule row `i`.
fn rule_values(ui: &mut egui::Ui, rule: &mut Rule, i: usize) {
    let n = i + 1;
    match rule {
        Rule::Rating { compare, stars } => {
            compare_menu(ui, compare, false, i);
            let _ = egui::ComboBox::from_id_salt(("smart-stars", i))
                .selected_text(stars_text(*stars))
                .show_ui(ui, |ui| {
                    for s in 0..=MAX_RATING {
                        ui.selectable_value(stars, s, stars_text(s));
                    }
                })
                .response
                .accessible_name(format!("Rule {n} stars"));
        }
        Rule::Flag { flag } => {
            ui.label("is");
            let name = |f: Flag| match f {
                Flag::Pick => "Picked",
                Flag::Unflagged => "Unflagged",
                Flag::Reject => "Rejected",
            };
            let _ = egui::ComboBox::from_id_salt(("smart-flag", i))
                .selected_text(name(*flag))
                .show_ui(ui, |ui| {
                    for f in [Flag::Pick, Flag::Unflagged, Flag::Reject] {
                        ui.selectable_value(flag, f, name(f));
                    }
                })
                .response
                .accessible_name(format!("Rule {n} flag"));
        }
        Rule::Label { label } => {
            ui.label("is");
            let name = |l: ColorLabel| {
                if l == ColorLabel::None {
                    "No label"
                } else {
                    l.name()
                }
            };
            let _ = egui::ComboBox::from_id_salt(("smart-label", i))
                .selected_text(name(*label))
                .show_ui(ui, |ui| {
                    for l in ColorLabel::LABELS.into_iter().chain([ColorLabel::None]) {
                        ui.selectable_value(label, l, name(l));
                    }
                })
                .response
                .accessible_name(format!("Rule {n} label"));
        }
        Rule::Edited { edited } => {
            let name = |e: bool| if e { "are saved" } else { "are not saved" };
            let _ = egui::ComboBox::from_id_salt(("smart-edited", i))
                .selected_text(name(*edited))
                .show_ui(ui, |ui| {
                    for e in [true, false] {
                        ui.selectable_value(edited, e, name(e));
                    }
                })
                .response
                .accessible_name(format!("Rule {n} edits"));
        }
        Rule::Keyword { text, value }
        | Rule::FileName { text, value }
        | Rule::Camera { text, value }
        | Rule::Lens { text, value } => {
            let _ = egui::ComboBox::from_id_salt(("smart-text", i))
                .selected_text(text_match_label(*text))
                .show_ui(ui, |ui| {
                    for t in [TextMatch::Contains, TextMatch::DoesNotContain, TextMatch::Is] {
                        ui.selectable_value(text, t, text_match_label(t));
                    }
                })
                .response
                .accessible_name(format!("Rule {n} match"));
            let field = ui.add(egui::TextEdit::singleline(value).desired_width(120.0));
            let _ = field.accessible_name(format!("Rule {n} text"));
        }
        Rule::Captured { compare, date } => {
            compare_menu(ui, compare, true, i);
            let field = ui.add(
                egui::TextEdit::singleline(date)
                    .hint_text("2024-06-15")
                    .desired_width(90.0),
            );
            let _ = field.accessible_name(format!("Rule {n} date"));
        }
    }
}

fn compare_menu(ui: &mut egui::Ui, compare: &mut Compare, dated: bool, i: usize) {
    let _ = egui::ComboBox::from_id_salt(("smart-compare", i))
        .selected_text(compare_label(*compare, dated))
        .show_ui(ui, |ui| {
            for c in [Compare::AtLeast, Compare::AtMost, Compare::Exactly] {
                ui.selectable_value(compare, c, compare_label(c, dated));
            }
        })
        .response
        .accessible_name(format!("Rule {} comparison", i + 1));
}

fn stars_text(stars: u8) -> String {
    match stars {
        0 => "no stars".into(),
        1 => "1 star".into(),
        s => format!("{s} stars"),
    }
}
