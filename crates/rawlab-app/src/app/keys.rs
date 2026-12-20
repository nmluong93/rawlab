//! Keyboard shortcuts of the window and the photo view. Commands go by the user's keys
//! (`crate::state::Keymap`); the fixed keys shown to the user are `crate::state::SHORTCUTS`,
//! keep that list in step with these handlers.

use super::RawlabApp;
use crate::state::{AutoTarget, Command, MaskMode, Module};

impl RawlabApp {
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        if self.settings_dialog.is_some() || self.shortcut_editor.capturing.is_some() {
            // While the shortcuts window waits for a new key, that key must not run anything.
            return;
        }
        self.settings_shortcuts(ctx);
        if self.module == Module::Develop && self.photo.is_some() && !typing {
            self.crop_shortcuts(ctx);
            if !self.panel.crop.active {
                self.view_shortcuts(ctx);
            }
        }
        if self.module == Module::Library
            && self.loupe.open
            && self.photo.is_some()
            && !typing
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Z))
        {
            self.view.toggle_zoom(None);
        }
        if self.confirm_remove.is_none() {
            self.mark_shortcuts(ctx);
        }
        let fired = self.fired_commands(ctx, typing);
        let has = |c: Command| fired.contains(&c);
        let help = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut, Modifiers};
            i.consume_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, Key::Slash))
                || (!typing && i.consume_key(Modifiers::SHIFT, Key::Questionmark))
                || (!typing && i.consume_key(Modifiers::NONE, Key::Questionmark))
        });
        if help {
            self.show_shortcuts = !self.show_shortcuts;
        }
        // Tab moves focus in a dialog, so it hides panels only when none is open.
        let dialog = self.export_dialog || self.show_shortcuts || self.import_dialog.is_some();
        if !typing && !dialog && self.gate.is_none() {
            // Shift first: a pattern without Shift also matches a press with Shift held.
            let (all, sides) = ctx.input_mut(|i| {
                use egui::{Key, Modifiers};
                let all = i.consume_key(Modifiers::SHIFT, Key::Tab);
                (all, !all && i.consume_key(Modifiers::NONE, Key::Tab))
            });
            if all || sides {
                // egui would also read Tab as "focus the next widget", and a focused widget
                // turns the single-key shortcuts off. Nothing has focus here, so keep it so.
                ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
            if all {
                self.settings.panels.toggle_all();
            } else if sides {
                self.settings.panels.toggle_sides();
            }
        }
        if has(Command::VirtualCopy) {
            // The active photo: the one in Develop, or the Library's.
            let id = match self.module {
                Module::Develop => self.photo.as_ref().and_then(|p| p.id),
                Module::Library => self.library.selected(),
            };
            if let Some(id) = id {
                self.create_virtual_copy(id);
                if self.module == Module::Develop
                    && let Some(copy) = self.library.selected()
                {
                    self.open_photo(copy, ctx);
                }
            }
        }
        if has(Command::SaveMetadata) {
            self.save_metadata_to_files(ctx);
        }
        if has(Command::TechnicalInfo) {
            self.panel.technical = !self.panel.technical;
        }
        let (prev, next) = (has(Command::PreviousPhoto), has(Command::NextPhoto));
        if self.module == Module::Develop && (prev || next) {
            let current = self.photo.as_ref().and_then(|p| p.id);
            if let Some(id) = self.library.neighbor(current, if next { 1 } else { -1 }) {
                self.open_photo(id, ctx);
            }
        }
        if has(Command::Open) {
            self.pick_and_open(ctx);
        }
        if has(Command::Import) {
            self.pick_and_import(false, ctx);
        }
        if has(Command::Grid) {
            self.show_library(ctx);
        }
        if has(Command::Develop) {
            self.show_develop();
        }
        if has(Command::Loupe) {
            self.toggle_loupe(ctx);
        }
        if has(Command::Compare) {
            self.toggle_compare(ctx);
        }
        if has(Command::Export) && !self.export_sources().is_empty() {
            self.export_dialog = true;
        }
        if self.module == Module::Develop {
            if has(Command::AutoWhiteBalance) {
                self.start_auto(AutoTarget::WhiteBalance, ctx);
            } else if has(Command::AutoTone) {
                self.start_auto(AutoTarget::Tone, ctx);
            }
        }
        if let Some(p) = &mut self.photo
            && self.module == Module::Develop
        {
            if has(Command::Redo) {
                p.state.redo();
            } else if has(Command::Undo) {
                p.state.undo();
            }
        }
    }

    /// The commands whose keys (the user's, see `Keymap`) were pressed this frame, each key
    /// consumed. Keys without Cmd only count while no text field has focus, and Compare's key
    /// belongs to the crop tool while it is open.
    fn fired_commands(&self, ctx: &egui::Context, typing: bool) -> Vec<Command> {
        let order = self.settings.shortcuts.match_order();
        let cropping = self.panel.crop.active;
        ctx.input_mut(|i| {
            order
                .into_iter()
                .filter(|&(command, combo)| {
                    let blocked =
                        (typing && combo.is_typing_key()) || (cropping && command == Command::Compare);
                    !blocked && i.consume_shortcut(&egui::KeyboardShortcut::new(combo.modifiers(), combo.key))
                })
                .map(|(command, _)| command)
                .collect()
        })
    }

    /// Lightroom's photo view keys: Z zoom, \ Before/After, J clipping, Cmd+= and Cmd+- zoom
    /// steps.
    fn view_shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        self.spot_shortcuts(ctx);
        let cmd = Modifiers::COMMAND;
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::Z) {
                self.view.toggle_zoom(None);
            }
            if i.consume_key(Modifiers::NONE, Key::Backslash) {
                self.view.before = !self.view.before;
            }
            if i.consume_key(Modifiers::NONE, Key::J) {
                self.view.clipping = !self.view.clipping;
            }
            if i.consume_key(Modifiers::NONE, Key::W) {
                self.panel.picking_wb = !self.panel.picking_wb;
            }
            if self.panel.picking_wb && i.consume_key(Modifiers::NONE, Key::Escape) {
                self.panel.picking_wb = false;
            }
            let masks = &mut self.panel.masks;
            if i.consume_key(Modifiers::NONE, Key::M) {
                masks.active = !masks.active;
                if masks.active {
                    self.panel.spots.active = false;
                }
            }
            if masks.active && i.consume_key(Modifiers::NONE, Key::Escape) {
                if masks.mode == MaskMode::Edit {
                    masks.active = false;
                } else {
                    masks.mode = MaskMode::Edit;
                }
            }
            if masks.active
                && (i.consume_key(Modifiers::NONE, Key::Delete)
                    || i.consume_key(Modifiers::NONE, Key::Backspace))
                && let (Some(sel), Some(photo)) = (masks.selected, &mut self.photo)
            {
                let mut next = photo.state.recipe().masks.clone();
                if sel < next.len() {
                    next.remove(sel);
                    masks.fit(next.len());
                    photo.state.set_masks(next, true);
                }
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Equals))
                || i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Plus))
            {
                self.view.step_zoom(1);
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Minus)) {
                self.view.step_zoom(-1);
            }
        });
    }
}
