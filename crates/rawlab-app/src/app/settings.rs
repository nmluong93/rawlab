//! Copy / Paste and Sync of Develop settings, and presets: the keys, the dialogs and the
//! background Sync that writes other photos' recipes to the catalog.

use std::path::{Path, PathBuf};

use rawlab_core::lightroom::{PRESET_EXTENSIONS, read_preset};
use rawlab_core::presets::{PRESETS_DIR, delete_preset, load_presets, save_preset};
use rawlab_core::{Catalog, PhotoId};

use super::RawlabApp;
use crate::jobs::Job;
use crate::state::{
    CopiedSettings, GroupChoice, Module, SettingsDialog, new_preset, plan_preset_import,
    preset_import_status, sync_status,
};
use crate::ui::{DialogResult, PresetAction, settings_dialog};

impl RawlabApp {
    fn presets_dir(&self) -> Option<PathBuf> {
        Some(self.catalog_path.as_ref()?.parent()?.join(PRESETS_DIR))
    }

    pub(super) fn reload_presets(&mut self) {
        let Some(dir) = self.presets_dir() else { return };
        let (presets, errors) = load_presets(&dir);
        self.presets = presets;
        if let Some((path, e)) = errors.first() {
            self.status = format!("Could not read the preset {}: {e}", path.display());
        }
    }

    /// Cmd+Shift+C copies (asking which settings), Cmd+Shift+V pastes: onto the open photo in
    /// Develop, onto every selected photo in Library (Sync).
    pub(super) fn settings_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let both = Modifiers::COMMAND | Modifiers::SHIFT;
        let (copy, paste) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&KeyboardShortcut::new(both, Key::C)),
                i.consume_shortcut(&KeyboardShortcut::new(both, Key::V)),
            )
        });
        if copy && self.photo.is_some() && self.module == Module::Develop {
            self.settings_dialog = Some(SettingsDialog::Copy(self.copy_groups.clone()));
        }
        if paste {
            match self.module {
                Module::Develop => self.paste_settings(),
                Module::Library => self.sync_selection(ctx),
            }
        }
    }

    fn paste_settings(&mut self) {
        let (Some(copied), Some(photo)) = (&self.copied, &mut self.photo) else {
            return;
        };
        let next = copied.paste(photo.state.recipe());
        photo.state.apply_recipe(next, "Paste Settings");
        self.status = "Pasted settings.".into();
    }

    /// Paste the copied settings onto every selected photo. The open photo changes through its
    /// editor (so it can be undone); the others are written to the catalog by a worker.
    pub(super) fn sync_selection(&mut self, ctx: &egui::Context) {
        let Some(copied) = self.copied.clone() else {
            self.status = "Copy settings first (Cmd+Shift+C in Develop).".into();
            return;
        };
        let open_id = self.photo.as_ref().and_then(|p| p.id);
        let mut others: Vec<PhotoId> = Vec::new();
        for &id in self.library.selection() {
            if Some(id) == open_id {
                if let Some(p) = &mut self.photo {
                    let next = copied.paste(p.state.recipe());
                    p.state.apply_recipe(next, "Sync Settings");
                }
            } else {
                others.push(id);
            }
        }
        let Some(path) = self.catalog_path.clone() else {
            return;
        };
        if others.is_empty() {
            self.status = sync_status(usize::from(open_id.is_some()), &[]);
            return;
        }
        self.syncing = Some(format!("Syncing {} photos...", others.len()));
        self.jobs.spawn(ctx, move || {
            let mut done = Vec::new();
            let mut failed = Vec::new();
            match Catalog::open(&path) {
                Ok(catalog) => {
                    for id in others {
                        let r = catalog
                            .recipe(id)
                            .map(|old| copied.paste(&old))
                            .and_then(|next| catalog.save_recipe(id, &next).map(|_| next));
                        match r {
                            Ok(next) => done.push((id, next != rawlab_core::EditRecipe::default())),
                            Err(e) => failed.push(format!("photo {}: {e}", id.0)),
                        }
                    }
                }
                Err(e) => failed.push(e.to_string()),
            }
            Job::Synced(done, failed)
        });
    }

    pub(super) fn synced(&mut self, done: Vec<(PhotoId, bool)>, failed: Vec<String>) {
        self.syncing = None;
        for &(id, edited) in &done {
            self.library.set_edited(id, edited);
        }
        self.status = sync_status(done.len(), &failed);
    }

    /// The Copy or New Preset dialog, while open.
    pub(super) fn show_settings_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = &mut self.settings_dialog else {
            return;
        };
        let Some(result) = settings_dialog(ctx, dialog) else {
            return;
        };
        let dialog = self.settings_dialog.take().expect("open");
        if result == DialogResult::Cancel {
            return;
        }
        let Some(photo) = &self.photo else { return };
        match dialog {
            SettingsDialog::Copy(groups) => {
                let copied = CopiedSettings {
                    from: photo.state.recipe().clone(),
                    groups: groups.0.clone(),
                };
                self.status = copied.summary();
                self.copy_groups = groups;
                self.copied = Some(copied);
            }
            SettingsDialog::SavePreset { name, groups } => {
                let preset = match new_preset(&name, &groups, photo.state.recipe()) {
                    Ok(p) => p,
                    Err(e) => {
                        self.status = e;
                        // Keep the dialog open so the name or groups can be fixed.
                        self.settings_dialog = Some(SettingsDialog::SavePreset { name, groups });
                        return;
                    }
                };
                let Some(dir) = self.presets_dir() else { return };
                self.status = match save_preset(&dir, &preset) {
                    Ok(_) => format!("Saved the preset {}.", preset.name),
                    Err(e) => format!("Could not save the preset: {e}"),
                };
                self.reload_presets();
            }
        }
    }

    pub(super) fn preset_action(&mut self, action: PresetAction) {
        match action {
            PresetAction::Apply(i) => {
                let (Some(preset), Some(photo)) = (self.presets.get(i), &mut self.photo) else {
                    return;
                };
                let next = preset.apply(photo.state.recipe());
                photo
                    .state
                    .apply_recipe(next, &format!("Preset: {}", preset.name));
                self.status = format!("Applied the preset {}.", preset.name);
            }
            PresetAction::Delete(i) => {
                let (Some(preset), Some(dir)) = (self.presets.get(i), self.presets_dir()) else {
                    return;
                };
                if let Err(e) = delete_preset(&dir, &preset.name) {
                    self.status = format!("Could not delete the preset: {e}");
                }
                self.reload_presets();
            }
            PresetAction::New => {
                self.settings_dialog = Some(SettingsDialog::SavePreset {
                    name: String::new(),
                    groups: GroupChoice::default(),
                });
            }
            PresetAction::ImportLightroom => {
                let Some(files) = rfd::FileDialog::new()
                    .set_title("Import Lightroom presets")
                    .add_filter("Lightroom presets", &PRESET_EXTENSIONS)
                    .pick_files()
                else {
                    return;
                };
                self.import_lightroom_presets(&files);
            }
        }
    }

    /// Read the Lightroom preset files and save them as presets of the open library. The
    /// files are only read; a preset never replaces one already saved.
    pub(super) fn import_lightroom_presets(&mut self, files: &[PathBuf]) {
        let Some(dir) = self.presets_dir() else {
            self.status = "Open a library first to import presets into it.".into();
            return;
        };
        let read = files
            .iter()
            .map(|f| (f.clone(), read_preset(Path::new(f))))
            .collect();
        let existing: Vec<&str> = self.presets.iter().map(|p| p.name.as_str()).collect();
        let mut import = plan_preset_import(read, &existing);
        let mut saved = 0;
        for preset in &import.presets {
            match save_preset(&dir, preset) {
                Ok(_) => saved += 1,
                Err(e) => import.failed.push((preset.name.clone(), e.to_string())),
            }
        }
        self.reload_presets();
        self.status = preset_import_status(&import, saved);
    }
}
