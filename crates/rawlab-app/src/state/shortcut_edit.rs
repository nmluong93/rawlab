//! Editing the user's keys in the shortcuts window: which command is waiting for a key,
//! and what a pressed key does to the keymap.

use egui::{Key, Modifiers};

use super::{Command, KeyCombo, Keymap};

/// The shortcuts window's editing state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShortcutEditor {
    /// The command waiting for its new key. While set, the app's shortcuts are off, so the
    /// key pressed reaches the editor instead of running a command.
    pub capturing: Option<Command>,
    /// Why the last key was refused, shown under the list.
    pub message: Option<String>,
}

impl ShortcutEditor {
    /// Start waiting for a key for `command`.
    pub fn start(&mut self, command: Command) {
        self.capturing = Some(command);
        self.message = None;
    }

    /// A key pressed while waiting: Esc alone cancels, any other key is offered to the keymap.
    /// Returns true when the keymap changed.
    pub fn key_pressed(&mut self, keymap: &mut Keymap, modifiers: Modifiers, key: Key) -> bool {
        let Some(command) = self.capturing.take() else {
            return false;
        };
        if key == Key::Escape && !modifiers.any() {
            self.message = None;
            return false;
        }
        if modifiers.ctrl && (modifiers.mac_cmd || !modifiers.command) {
            // Control on a Mac, alone or with Cmd: the keymap stores only Cmd, Shift and
            // Option, so the key would be saved without it.
            self.message = Some("Control cannot be part of a shortcut. Use Cmd, Shift or Option.".into());
            return false;
        }
        let combo = KeyCombo::pressed(modifiers, key);
        let before = keymap.combo(command);
        match keymap.set(command, combo) {
            Ok(()) => {
                self.message = None;
                before != combo
            }
            Err(conflict) => {
                self.message = Some(conflict.message(combo));
                false
            }
        }
    }

    /// Give `command` its default key back. Returns true when the keymap changed.
    pub fn reset(&mut self, keymap: &mut Keymap, command: Command) -> bool {
        self.capturing = None;
        let before = keymap.combo(command);
        match keymap.reset(command) {
            Ok(()) => {
                self.message = None;
                before != keymap.combo(command)
            }
            Err(conflict) => {
                self.message = Some(conflict.message(command.default_combo()));
                false
            }
        }
    }

    /// Every command back to its default key. Returns true when the keymap changed.
    pub fn reset_all(&mut self, keymap: &mut Keymap) -> bool {
        self.capturing = None;
        self.message = None;
        let changed = *keymap != Keymap::default();
        keymap.reset_all();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pressed_key_becomes_the_commands_key() {
        let (mut editor, mut keymap) = (ShortcutEditor::default(), Keymap::default());
        editor.start(Command::Export);
        assert!(editor.key_pressed(&mut keymap, Modifiers::COMMAND, Key::K));
        assert_eq!(
            keymap.combo(Command::Export).text(),
            KeyCombo::new(true, false, Key::K).text()
        );
        assert_eq!(editor.capturing, None);
    }

    #[test]
    fn escape_cancels_and_a_taken_key_is_refused() {
        let (mut editor, mut keymap) = (ShortcutEditor::default(), Keymap::default());
        editor.start(Command::Export);
        assert!(!editor.key_pressed(&mut keymap, Modifiers::NONE, Key::Escape));
        assert_eq!(keymap, Keymap::default());
        editor.start(Command::Export);
        let open = Command::Open.default_combo();
        assert!(!editor.key_pressed(&mut keymap, open.modifiers(), open.key));
        assert_eq!(keymap.combo(Command::Export), Command::Export.default_combo());
        assert!(editor.message.as_deref().unwrap().contains(Command::Open.label()));
    }

    #[test]
    fn mac_control_is_refused() {
        let (mut editor, mut keymap) = (ShortcutEditor::default(), Keymap::default());
        editor.start(Command::Export);
        assert!(!editor.key_pressed(
            &mut keymap,
            Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            },
            Key::K
        ));
        assert_eq!(keymap, Keymap::default());
        assert!(editor.message.is_some());
        editor.start(Command::Export);
        let cmd_ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::MAC_CMD
        };
        assert!(!editor.key_pressed(&mut keymap, cmd_ctrl, Key::K));
        assert_eq!(keymap, Keymap::default());
    }

    #[test]
    fn keys_without_a_capture_do_nothing() {
        let (mut editor, mut keymap) = (ShortcutEditor::default(), Keymap::default());
        assert!(!editor.key_pressed(&mut keymap, Modifiers::COMMAND, Key::K));
        assert_eq!(keymap, Keymap::default());
    }

    #[test]
    fn reset_and_reset_all_restore_defaults() {
        let (mut editor, mut keymap) = (ShortcutEditor::default(), Keymap::default());
        editor.start(Command::Export);
        editor.key_pressed(&mut keymap, Modifiers::COMMAND, Key::K);
        editor.start(Command::Grid);
        editor.key_pressed(&mut keymap, Modifiers::COMMAND, Key::L);
        assert!(editor.reset(&mut keymap, Command::Export));
        assert!(!keymap.is_custom(Command::Export));
        assert!(keymap.is_custom(Command::Grid));
        assert!(editor.reset_all(&mut keymap));
        assert_eq!(keymap, Keymap::default());
        assert!(!editor.reset_all(&mut keymap));
    }
}
