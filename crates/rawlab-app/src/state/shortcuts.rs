//! The fixed keyboard shortcuts, listed once for the shortcuts window (Cmd+/ or ?). The handlers
//! live with the code they drive; a test keeps this list free of clashes. Commands the user
//! can give other keys live in `keymap`.

/// One shortcut: where it works, its keys, and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub area: &'static str,
    pub keys: &'static str,
    pub action: &'static str,
}

const fn s(area: &'static str, keys: &'static str, action: &'static str) -> Shortcut {
    Shortcut { area, keys, action }
}

/// The fixed shortcuts, grouped by area in display order. The commands whose keys the user
/// can change are listed from `super::keymap::Command` instead.
pub const SHORTCUTS: &[Shortcut] = &[
    s("Everywhere", "Cmd+/ or ?", "Show this list"),
    s("Everywhere", "Tab", "Hide or show the side panels"),
    s("Everywhere", "Shift+Tab", "Hide or show all panels"),
    s("Everywhere", "1-5 / 0", "Rate / clear rating"),
    s("Everywhere", "P / X / U", "Pick / reject / unflag"),
    s(
        "Everywhere",
        "6 / 7 / 8 / 9",
        "Red / yellow / green / blue label (again: clear)",
    ),
    s(
        "Everywhere",
        "Shift+P / X / U",
        "Pick / reject / unflag, then the next photo",
    ),
    s("Library", "Arrow keys", "Move the selection"),
    s("Library", "Enter", "Open in Develop"),
    s("Library", "Cmd+Shift+V", "Sync copied settings to the selection"),
    s("Loupe", "Left / Right", "Previous / next photo"),
    s("Loupe", "Z or click", "Fit / 1:1 zoom"),
    s("Loupe", "Enter", "Open in Develop"),
    s("Loupe", "Esc", "Back to the grid"),
    s("Compare", "Left / Right", "Previous / next candidate"),
    s("Compare", "Up", "Swap the select and the candidate"),
    s(
        "Compare",
        "Down",
        "Keep the candidate, compare it with the next photo",
    ),
    s("Compare", "Click a photo", "Make it the one marks apply to"),
    s("Compare", "Enter / Esc", "Open in Develop / back to the grid"),
    s(
        "Library",
        "Cmd+click / Shift+click / Cmd+A",
        "Add to / extend / select all",
    ),
    s("Develop", "Shift+double-click a slider", "Auto for that slider"),
    s("Develop", "Cmd+Shift+C / Cmd+Shift+V", "Copy / paste settings"),
    s("Develop", "Z or click", "Fit / 1:1 zoom"),
    s("Develop", "Cmd+= / Cmd+-", "Zoom in / out"),
    s("Develop", "\\", "Before / after"),
    s("Develop", "J", "Show clipping"),
    s("Develop", "W", "White balance eyedropper (Esc cancels)"),
    s("Develop", "M", "Masks tool on the photo (Esc leaves it)"),
    s("Develop", "Q", "Spot removal on the photo (Esc leaves it)"),
    s("Develop", "[ / ]", "Smaller / larger spot"),
    s("Develop", "Delete (Spot removal)", "Delete the selected spot"),
    s("Develop", "Delete (Masks tool)", "Delete the selected mask"),
    s("Develop", "R", "Crop & Straighten"),
    s("Develop", "Arrow keys over a slider", "Nudge it (Shift: 10x)"),
    s("Develop", "Double-click a slider or its name", "Reset it"),
    s("Crop", "Enter / R", "Apply the crop"),
    s("Crop", "Esc", "Cancel the crop"),
    s("Crop", "X", "Swap the ratio to portrait or landscape"),
    s("Crop", "Cmd+drag", "Draw a line to level"),
];

/// The areas in display order.
pub fn shortcut_areas() -> Vec<&'static str> {
    let mut areas: Vec<&str> = Vec::new();
    for sc in SHORTCUTS {
        if !areas.contains(&sc.area) {
            areas.push(sc.area);
        }
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_keys_are_listed_twice_in_one_area() {
        for (i, a) in SHORTCUTS.iter().enumerate() {
            for b in &SHORTCUTS[i + 1..] {
                assert!(
                    !(a.area == b.area && a.keys == b.keys),
                    "{a:?} clashes with {b:?}"
                );
            }
        }
    }

    #[test]
    fn areas_keep_their_order() {
        assert_eq!(
            shortcut_areas(),
            vec!["Everywhere", "Library", "Loupe", "Compare", "Develop", "Crop"]
        );
    }

    #[test]
    fn crop_keys_do_not_shadow_develop_keys_in_use() {
        // R toggles the tool in both; the others are only active while it is open.
        let develop: Vec<&str> = SHORTCUTS
            .iter()
            .filter(|s| s.area == "Develop")
            .map(|s| s.keys)
            .collect();
        for c in SHORTCUTS.iter().filter(|s| s.area == "Crop") {
            assert!(!develop.contains(&c.keys), "{c:?}");
        }
    }
}
