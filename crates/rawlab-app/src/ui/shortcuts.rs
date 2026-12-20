//! The keyboard shortcuts window: the commands whose keys the user can change, with an
//! editor for them, then the fixed shortcuts.

use crate::state::{Command, Keymap, SHORTCUTS, ShortcutEditor, shortcut_areas};

/// Draw the window. Returns true when the user changed a key, so the app saves its settings.
pub fn shortcuts_window(
    ctx: &egui::Context,
    open: &mut bool,
    keymap: &mut Keymap,
    editor: &mut ShortcutEditor,
) -> bool {
    if !*open {
        editor.capturing = None;
        return false;
    }
    let mut changed = false;
    egui::Window::new("Keyboard shortcuts")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .vscroll(true)
        .show(ctx, |ui| {
            ui.label("Click a key to change it, then press the new keys. Esc cancels.");
            if let Some(message) = &editor.message {
                ui.colored_label(ui.visuals().warn_fg_color, message);
            }
            ui.add_space(4.0);
            for area in shortcut_areas() {
                ui.strong(area);
                egui::Grid::new(area).num_columns(3).striped(true).show(ui, |ui| {
                    for command in Command::ALL.into_iter().filter(|c| c.area() == area) {
                        changed |= command_row(ui, command, keymap, editor);
                        ui.end_row();
                    }
                    for sc in SHORTCUTS.iter().filter(|s| s.area == area) {
                        ui.label(sc.action);
                        ui.monospace(sc.keys);
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
            }
            let custom = *keymap != Keymap::default();
            if ui
                .add_enabled(custom, egui::Button::new("Reset all keys"))
                .clicked()
            {
                changed |= editor.reset_all(keymap);
            }
        });
    if !*open {
        editor.capturing = None;
    }
    changed
}

/// One changeable command: its key button, its name, and Reset when it has a custom key.
fn command_row(
    ui: &mut egui::Ui,
    command: Command,
    keymap: &mut Keymap,
    editor: &mut ShortcutEditor,
) -> bool {
    let waiting = editor.capturing == Some(command);
    let text = if waiting {
        "Press keys…".to_string()
    } else {
        keymap.combo(command).text()
    };
    let label = ui.label(command.label());
    let key = ui
        .add(egui::Button::new(egui::RichText::new(text).monospace()).selected(waiting))
        .labelled_by(label.id)
        .on_hover_text("Click, then press the new keys");
    if key.clicked() {
        editor.start(command);
    } else if waiting && key.clicked_elsewhere() {
        editor.capturing = None;
    }
    let mut changed = false;
    if keymap.is_custom(command)
        && ui
            .small_button("Reset")
            .on_hover_text(format!("Back to {}", command.default_combo().text()))
            .clicked()
    {
        changed = editor.reset(keymap, command);
    }
    changed
}

/// While a command waits for its key, take the first key pressed this frame and give it to
/// the editor. The app calls this first in each frame, before its shortcuts and modules, so
/// the key reaches nothing else. Returns true when the keymap changed.
pub fn capture_shortcut_key(ctx: &egui::Context, keymap: &mut Keymap, editor: &mut ShortcutEditor) -> bool {
    if editor.capturing.is_none() {
        return false;
    }
    let pressed = ctx.input_mut(|i| {
        let at = i.events.iter().position(|e| {
            matches!(
                e,
                egui::Event::Key {
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        })?;
        match i.events.remove(at) {
            egui::Event::Key { key, modifiers, .. } => Some((modifiers, key)),
            _ => None,
        }
    });
    pressed.is_some_and(|(modifiers, key)| editor.key_pressed(keymap, modifiers, key))
}
