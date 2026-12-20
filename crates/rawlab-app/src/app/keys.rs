//! Keyboard shortcuts of the window and the photo view. The list shown to the user is
//! `crate::state::SHORTCUTS`; keep it in step with these handlers.

use super::RawlabApp;
use crate::state::{AutoTarget, MaskMode, Module};

impl RawlabApp {
    pub(super) fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        if self.settings_dialog.is_some() {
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
        let (open, import, export, redo, undo, library, develop, auto_wb, auto) = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut, Modifiers};
            let cmd = Modifiers::COMMAND;
            // Lightroom's G (grid) and D (develop), only while no text field has focus.
            let mut letter = |k| !typing && i.consume_key(Modifiers::NONE, k);
            let (g, d) = (letter(Key::G), letter(Key::D));
            (
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::O)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::I)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::E)),
                // Redo first: egui matches Cmd+Z even when Shift is also held.
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Z)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Z)),
                g,
                d,
                // Auto white balance first, for the same reason as redo.
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::U)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::U)),
            )
        });
        // E after Cmd+E is consumed above: Lightroom's loupe key, in and out.
        let loupe = !typing && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::E));
        // C: compare, in and out. Not while cropping, where keys belong to the crop tool.
        let compare = !typing
            && !self.panel.crop.active
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::C));
        let (help, technical, prev, next, virtual_copy, save_metadata) = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut, Modifiers};
            let cmd = Modifiers::COMMAND;
            (
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Slash))
                    || (!typing && i.consume_key(Modifiers::SHIFT, Key::Questionmark))
                    || (!typing && i.consume_key(Modifiers::NONE, Key::Questionmark)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::D)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::ArrowLeft)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::ArrowRight)),
                // Cmd+' as in Lightroom.
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Quote)),
                // Cmd+S: Lightroom's Save Metadata to File.
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::S)),
            )
        });
        if help {
            self.show_shortcuts = !self.show_shortcuts;
        }
        if virtual_copy {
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
        if save_metadata {
            self.save_metadata_to_files(ctx);
        }
        if technical {
            self.panel.technical = !self.panel.technical;
        }
        if self.module == Module::Develop && (prev || next) {
            let current = self.photo.as_ref().and_then(|p| p.id);
            if let Some(id) = self.library.neighbor(current, if next { 1 } else { -1 }) {
                self.open_photo(id, ctx);
            }
        }
        if open {
            self.pick_and_open(ctx);
        }
        if import {
            self.pick_and_import(false, ctx);
        }
        if library {
            self.show_library(ctx);
        }
        if develop {
            self.show_develop();
        }
        if loupe {
            self.toggle_loupe(ctx);
        }
        if compare {
            self.toggle_compare(ctx);
        }
        if export && !self.export_sources().is_empty() {
            self.export_dialog = true;
        }
        if self.module == Module::Develop {
            if auto_wb {
                self.start_auto(AutoTarget::WhiteBalance, ctx);
            } else if auto {
                self.start_auto(AutoTarget::Tone, ctx);
            }
        }
        if let Some(p) = &mut self.photo
            && self.module == Module::Develop
        {
            if redo {
                p.state.redo();
            } else if undo {
                p.state.undo();
            }
        }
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
