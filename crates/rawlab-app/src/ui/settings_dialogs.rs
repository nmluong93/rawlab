//! The Copy Settings and Save Preset dialogs, and the Presets list in Develop.

use rawlab_core::SettingGroup;
use rawlab_core::presets::Preset;

use crate::state::{GroupChoice, SettingsDialog};

/// What the user did with an open dialog this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogResult {
    Confirm,
    Cancel,
}

fn group_boxes(ui: &mut egui::Ui, groups: &mut GroupChoice) {
    ui.horizontal(|ui| {
        if ui.small_button("Check all").clicked() {
            groups.all(true);
        }
        if ui.small_button("Check none").clicked() {
            groups.all(false);
        }
    });
    for g in SettingGroup::ALL {
        let mut on = groups.contains(g);
        if ui.checkbox(&mut on, g.label()).changed() {
            groups.set(g, on);
        }
    }
}

pub fn settings_dialog(ctx: &egui::Context, dialog: &mut SettingsDialog) -> Option<DialogResult> {
    let (title, confirm) = match dialog {
        SettingsDialog::Copy(_) => ("Copy Settings", "Copy"),
        SettingsDialog::SavePreset { .. } => ("New Preset", "Save"),
    };
    let mut result = None;
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            match dialog {
                SettingsDialog::Copy(groups) => group_boxes(ui, groups),
                SettingsDialog::SavePreset { name, groups } => {
                    ui.horizontal(|ui| {
                        ui.label("Name:");
                        ui.text_edit_singleline(name)
                            .accessible_name("Preset name")
                            .request_focus();
                    });
                    ui.label("Settings the preset sets:");
                    group_boxes(ui, groups);
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(confirm).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    result = Some(DialogResult::Confirm);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    result = Some(DialogResult::Cancel);
                }
            });
        });
    result
}

/// What the user did in the Presets list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetAction {
    Apply(usize),
    Delete(usize),
    New,
    /// Import Lightroom presets (.xmp or .lrtemplate files).
    ImportLightroom,
}

pub fn presets_section(ui: &mut egui::Ui, presets: &[Preset]) -> Option<PresetAction> {
    let mut action = None;
    egui::CollapsingHeader::new("Presets")
        .default_open(false)
        .show(ui, |ui| {
            if presets.is_empty() {
                ui.weak("No presets yet.");
            }
            for (i, p) in presets.iter().enumerate() {
                let groups: Vec<&str> = p.groups.iter().map(|g| g.label()).collect();
                let source = if p.lightroom.is_some() {
                    "\nImported from Lightroom."
                } else {
                    ""
                };
                let r = ui.selectable_label(false, &p.name).on_hover_text(format!(
                    "Sets: {}{source}\nRight-click to delete.",
                    groups.join(", ")
                ));
                if r.clicked() {
                    action = Some(PresetAction::Apply(i));
                }
                r.context_menu(|ui| {
                    if ui.button("Delete preset").clicked() {
                        action = Some(PresetAction::Delete(i));
                        ui.close();
                    }
                });
            }
            if ui.button("New preset from these settings...").clicked() {
                action = Some(PresetAction::New);
            }
            if ui.button("Import Lightroom presets...").clicked() {
                action = Some(PresetAction::ImportLightroom);
            }
        });
    action
}
