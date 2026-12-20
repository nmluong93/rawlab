//! Custom keyboard shortcuts: the commands whose keys the user can change, their default keys
//! (Lightroom's where it has one), and the user's own choices, kept in this computer's
//! settings. Keys that tools use while they are open (ratings, flags, labels, zoom, crop,
//! masks) stay fixed and are reserved, so a custom key never takes one of theirs.

use std::collections::BTreeMap;

use egui::{Key, Modifiers};
use serde::{Deserialize, Serialize};

/// A command whose key can be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Command {
    Open,
    Import,
    Export,
    SaveMetadata,
    Grid,
    Develop,
    Loupe,
    Compare,
    VirtualCopy,
    TechnicalInfo,
    Undo,
    Redo,
    AutoTone,
    AutoWhiteBalance,
    PreviousPhoto,
    NextPhoto,
}

impl Command {
    pub const ALL: [Command; 16] = [
        Command::Open,
        Command::Import,
        Command::Export,
        Command::SaveMetadata,
        Command::Grid,
        Command::Develop,
        Command::Loupe,
        Command::Compare,
        Command::VirtualCopy,
        Command::TechnicalInfo,
        Command::Undo,
        Command::Redo,
        Command::AutoTone,
        Command::AutoWhiteBalance,
        Command::PreviousPhoto,
        Command::NextPhoto,
    ];

    /// The name stored in the settings file; never changes once shipped.
    fn id(self) -> &'static str {
        match self {
            Command::Open => "open",
            Command::Import => "import",
            Command::Export => "export",
            Command::SaveMetadata => "save_metadata",
            Command::Grid => "grid",
            Command::Develop => "develop",
            Command::Loupe => "loupe",
            Command::Compare => "compare",
            Command::VirtualCopy => "virtual_copy",
            Command::TechnicalInfo => "technical_info",
            Command::Undo => "undo",
            Command::Redo => "redo",
            Command::AutoTone => "auto_tone",
            Command::AutoWhiteBalance => "auto_white_balance",
            Command::PreviousPhoto => "previous_photo",
            Command::NextPhoto => "next_photo",
        }
    }

    /// What the command does, as the shortcuts window lists it.
    pub fn label(self) -> &'static str {
        match self {
            Command::Open => "Open a photo (imports it)",
            Command::Import => "Import photos",
            Command::Export => "Export",
            Command::SaveMetadata => {
                "Save metadata (marks, keywords, edits) to XMP files beside the originals"
            }
            Command::Grid => "Library grid",
            Command::Develop => "Develop",
            Command::Loupe => "Library loupe (one photo large) / back to the grid",
            Command::Compare => "Compare two photos side by side (again: back to the grid)",
            Command::VirtualCopy => "Make a virtual copy of the photo",
            Command::TechnicalInfo => "Show technical info (render time, memory, recipe)",
            Command::Undo => "Undo",
            Command::Redo => "Redo",
            Command::AutoTone => "Auto tone",
            Command::AutoWhiteBalance => "Auto white balance",
            Command::PreviousPhoto => "Previous photo",
            Command::NextPhoto => "Next photo",
        }
    }

    /// The shortcuts window's area the command is listed under.
    pub fn area(self) -> &'static str {
        match self {
            Command::Undo
            | Command::Redo
            | Command::AutoTone
            | Command::AutoWhiteBalance
            | Command::PreviousPhoto
            | Command::NextPhoto => "Develop",
            _ => "Everywhere",
        }
    }

    /// The key it has until the user picks another.
    pub fn default_combo(self) -> KeyCombo {
        let (cmd, shift) = (true, true);
        match self {
            Command::Open => KeyCombo::new(cmd, false, Key::O),
            Command::Import => KeyCombo::new(cmd, shift, Key::I),
            Command::Export => KeyCombo::new(cmd, false, Key::E),
            Command::SaveMetadata => KeyCombo::new(cmd, false, Key::S),
            Command::Grid => KeyCombo::new(false, false, Key::G),
            Command::Develop => KeyCombo::new(false, false, Key::D),
            Command::Loupe => KeyCombo::new(false, false, Key::E),
            Command::Compare => KeyCombo::new(false, false, Key::C),
            Command::VirtualCopy => KeyCombo::new(cmd, false, Key::Quote),
            Command::TechnicalInfo => KeyCombo::new(cmd, shift, Key::D),
            Command::Undo => KeyCombo::new(cmd, false, Key::Z),
            Command::Redo => KeyCombo::new(cmd, shift, Key::Z),
            Command::AutoTone => KeyCombo::new(cmd, false, Key::U),
            Command::AutoWhiteBalance => KeyCombo::new(cmd, shift, Key::U),
            Command::PreviousPhoto => KeyCombo::new(cmd, false, Key::ArrowLeft),
            Command::NextPhoto => KeyCombo::new(cmd, false, Key::ArrowRight),
        }
    }
}

/// A key with Cmd (Ctrl off the Mac), Shift and Alt held or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl KeyCombo {
    pub const fn new(command: bool, shift: bool, key: Key) -> Self {
        Self {
            command,
            shift,
            alt: false,
            key,
        }
    }

    /// The combo of a key pressed with `modifiers`.
    pub fn pressed(modifiers: Modifiers, key: Key) -> Self {
        Self {
            command: modifiers.command,
            shift: modifiers.shift,
            alt: modifiers.alt,
            key,
        }
    }

    pub fn modifiers(self) -> Modifiers {
        let mut m = Modifiers::NONE;
        if self.command {
            m |= Modifiers::COMMAND;
        }
        if self.shift {
            m |= Modifiers::SHIFT;
        }
        if self.alt {
            m |= Modifiers::ALT;
        }
        m
    }

    /// How many modifiers it needs: combos needing more are matched first, since a key
    /// pressed with Shift also matches the same key without it.
    pub fn modifier_count(self) -> usize {
        [self.command, self.shift, self.alt]
            .iter()
            .filter(|m| **m)
            .count()
    }

    /// A key without Cmd would type into a text field, so it only works while none has focus.
    pub fn is_typing_key(self) -> bool {
        !self.command
    }

    /// `Cmd+Shift+E`, as stored and shown.
    pub fn text(self) -> String {
        let mut parts: Vec<&str> = Vec::new();
        if self.command {
            parts.push("Cmd");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        let key = match self.key {
            Key::Quote => "'",
            k => k.symbol_or_name(),
        };
        parts.push(key);
        parts.join("+")
    }

    /// Read [`KeyCombo::text`] back.
    pub fn parse(text: &str) -> Option<Self> {
        let mut combo = KeyCombo::new(false, false, Key::A);
        let mut key = None;
        // `Cmd++` names the Plus key: the last part is the key, even when it is `+`.
        let (mods, last) = match text.strip_suffix("++") {
            Some(m) => (m, "+"),
            None if text == "+" => ("", "+"),
            None => text.rsplit_once('+').unwrap_or(("", text)),
        };
        for part in mods.split('+').filter(|p| !p.is_empty()) {
            match part {
                "Cmd" => combo.command = true,
                "Shift" => combo.shift = true,
                "Alt" => combo.alt = true,
                _ => return None,
            }
        }
        if last == "'" {
            key = Some(Key::Quote);
        }
        combo.key = key.or_else(|| Key::from_name(last))?;
        Some(combo)
    }
}

/// Keys the fixed shortcuts use (ratings, flags, labels, the photo view and its tools, text
/// editing, the shortcuts window). A command cannot take one. The fixed handlers match keys
/// the way egui does, ignoring Shift and Alt they do not ask for, so a fixed key is taken
/// with any Shift and Alt.
pub fn reserved(combo: KeyCombo) -> bool {
    use Key::*;
    let plain = [
        Num0,
        Num1,
        Num2,
        Num3,
        Num4,
        Num5,
        Num6,
        Num7,
        Num8,
        Num9,
        P,
        X,
        U,
        Z,
        J,
        W,
        M,
        Q,
        R,
        Backslash,
        OpenBracket,
        CloseBracket,
        ArrowLeft,
        ArrowRight,
        ArrowUp,
        ArrowDown,
        Enter,
        Escape,
        Delete,
        Backspace,
        Tab,
        Space,
    ];
    let with_cmd = [A, C, V, X, Equals, Plus, Minus];
    matches!(combo.key, Questionmark | Slash)
        || (!combo.command && plain.contains(&combo.key))
        || (combo.command && with_cmd.contains(&combo.key))
}

/// Why a key could not be given to a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyConflict {
    /// Another command has it.
    Command(Command),
    /// A fixed shortcut uses it.
    Reserved,
}

impl KeyConflict {
    pub fn message(self, combo: KeyCombo) -> String {
        match self {
            KeyConflict::Command(c) => format!("{} is already the key for \"{}\".", combo.text(), c.label()),
            KeyConflict::Reserved => format!("{} is used by a fixed shortcut.", combo.text()),
        }
    }
}

/// The user's keys: only the commands they changed are stored, by command id, so a new
/// default reaches everyone who kept the old one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Keymap {
    custom: BTreeMap<String, String>,
}

impl Keymap {
    /// The key of `command`: the user's, or the default. A stored key this build cannot read
    /// counts as not set.
    pub fn combo(&self, command: Command) -> KeyCombo {
        self.custom
            .get(command.id())
            .and_then(|t| KeyCombo::parse(t))
            .unwrap_or_else(|| command.default_combo())
    }

    pub fn is_custom(&self, command: Command) -> bool {
        self.combo(command) != command.default_combo()
    }

    /// Give `command` the key `combo`, unless another command or a fixed shortcut has it.
    pub fn set(&mut self, command: Command, combo: KeyCombo) -> Result<(), KeyConflict> {
        if reserved(combo) {
            return Err(KeyConflict::Reserved);
        }
        if let Some(other) = Command::ALL
            .into_iter()
            .find(|&c| c != command && self.combo(c) == combo)
        {
            return Err(KeyConflict::Command(other));
        }
        if combo == command.default_combo() {
            self.custom.remove(command.id());
        } else {
            self.custom.insert(command.id().to_string(), combo.text());
        }
        Ok(())
    }

    /// Give `command` its default key back. Refused when another command took it meanwhile.
    pub fn reset(&mut self, command: Command) -> Result<(), KeyConflict> {
        self.set(command, command.default_combo())
    }

    pub fn reset_all(&mut self) {
        self.custom.clear();
    }

    /// `text` followed by the key of `command` in brackets, for a hover text.
    pub fn hint(&self, text: &str, command: Command) -> String {
        format!("{text} ({})", self.combo(command).text())
    }

    /// The commands in the order their keys must be matched: those needing more modifiers
    /// first, so Cmd+Shift+Z is not read as Cmd+Z.
    pub fn match_order(&self) -> Vec<(Command, KeyCombo)> {
        let mut all: Vec<(Command, KeyCombo)> =
            Command::ALL.into_iter().map(|c| (c, self.combo(c))).collect();
        all.sort_by_key(|(_, k)| std::cmp::Reverse(k.modifier_count()));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_distinct_and_free_of_fixed_keys() {
        for (i, a) in Command::ALL.iter().enumerate() {
            assert!(!reserved(a.default_combo()), "{a:?} uses a fixed key");
            for b in &Command::ALL[i + 1..] {
                assert_ne!(a.default_combo(), b.default_combo(), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn combos_read_back_from_their_text() {
        for c in Command::ALL {
            let k = c.default_combo();
            assert_eq!(KeyCombo::parse(&k.text()), Some(k), "{}", k.text());
        }
        let odd = [
            KeyCombo::pressed(Modifiers::COMMAND | Modifiers::ALT, Key::Plus),
            KeyCombo::pressed(Modifiers::SHIFT, Key::F5),
            KeyCombo::pressed(Modifiers::NONE, Key::Comma),
            KeyCombo::pressed(Modifiers::NONE, Key::Plus),
        ];
        for k in odd {
            assert_eq!(KeyCombo::parse(&k.text()), Some(k), "{}", k.text());
        }
        assert_eq!(Command::Redo.default_combo().text(), "Cmd+Shift+Z");
        assert_eq!(Command::VirtualCopy.default_combo().text(), "Cmd+'");
        assert_eq!(KeyCombo::parse("Hyper+K"), None);
        assert_eq!(KeyCombo::parse("Cmd+NoSuchKey"), None);
    }

    #[test]
    fn hints_name_the_users_key() {
        let mut map = Keymap::default();
        assert_eq!(map.hint("Browse", Command::Grid), "Browse (G)");
        map.set(Command::Grid, KeyCombo::new(true, false, Key::L))
            .unwrap();
        assert_eq!(map.hint("Browse", Command::Grid), "Browse (Cmd+L)");
    }

    #[test]
    fn a_key_is_changed_kept_and_reset() {
        let mut map = Keymap::default();
        let cmd_k = KeyCombo::new(true, false, Key::K);
        map.set(Command::Export, cmd_k).unwrap();
        assert_eq!(map.combo(Command::Export), cmd_k);
        assert!(map.is_custom(Command::Export));
        let json = serde_json::to_string(&map).unwrap();
        assert_eq!(json, r#"{"export":"Cmd+K"}"#);
        assert_eq!(serde_json::from_str::<Keymap>(&json).unwrap(), map);
        map.reset(Command::Export).unwrap();
        assert_eq!(map, Keymap::default(), "a default key is not stored");
    }

    #[test]
    fn a_taken_or_fixed_key_is_refused() {
        let mut map = Keymap::default();
        assert_eq!(
            map.set(Command::Export, Command::Open.default_combo()),
            Err(KeyConflict::Command(Command::Open))
        );
        for fixed in [
            KeyCombo::new(false, false, Key::Num3),
            KeyCombo::new(false, true, Key::P),
            KeyCombo::new(false, false, Key::Z),
            KeyCombo::new(true, false, Key::C),
            KeyCombo::new(false, false, Key::Escape),
            // The fixed handlers ignore Shift and Alt they do not ask for.
            KeyCombo::new(false, true, Key::Z),
            KeyCombo::pressed(Modifiers::ALT, Key::P),
            KeyCombo::new(true, true, Key::Equals),
            KeyCombo::new(false, true, Key::Questionmark),
        ] {
            assert_eq!(
                map.set(Command::Export, fixed),
                Err(KeyConflict::Reserved),
                "{}",
                fixed.text()
            );
        }
        assert_eq!(map, Keymap::default());
        // Swapping two keys goes through a free one.
        map.set(Command::Grid, KeyCombo::new(false, false, Key::F1))
            .unwrap();
        map.set(Command::Develop, KeyCombo::new(false, false, Key::G))
            .unwrap();
        map.set(Command::Grid, KeyCombo::new(false, false, Key::D))
            .unwrap();
        assert_eq!(map.combo(Command::Develop).key, Key::G);
        // Its default is taken now: resetting Develop is refused until Grid lets go of D.
        assert_eq!(
            map.reset(Command::Develop),
            Err(KeyConflict::Command(Command::Grid))
        );
        map.reset_all();
        assert_eq!(map, Keymap::default());
    }

    #[test]
    fn an_unreadable_stored_key_falls_back_to_the_default() {
        let map: Keymap = serde_json::from_str(r#"{"export":"Hyper+K","no_such_command":"Cmd+J"}"#).unwrap();
        assert_eq!(map.combo(Command::Export), Command::Export.default_combo());
    }

    #[test]
    fn more_modifiers_are_matched_first() {
        let order = Keymap::default().match_order();
        let at = |c| order.iter().position(|(x, _)| *x == c).unwrap();
        assert!(at(Command::Redo) < at(Command::Undo));
        assert!(at(Command::AutoWhiteBalance) < at(Command::AutoTone));
        assert!(at(Command::Export) < at(Command::Loupe));
    }
}
