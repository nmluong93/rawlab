//! Which panels around the photo are shown (Tab hides the side panels, Shift+Tab every panel)
//! and how wide the sliders in a panel are.

use serde::{Deserialize, Serialize};

/// The panels shown around the photo, in both modules. Kept in this computer's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelLayout {
    /// History in Develop, Collections in the Library.
    pub left: bool,
    /// The adjustments in Develop, photo info in the Library.
    pub right: bool,
    /// The filmstrip under the photo.
    pub filmstrip: bool,
}

impl Default for PanelLayout {
    fn default() -> Self {
        Self {
            left: true,
            right: true,
            filmstrip: true,
        }
    }
}

/// One of the panels, for the Panels menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelSide {
    Left,
    Right,
    Filmstrip,
}

impl PanelLayout {
    /// Tab: hide both side panels when both are shown, otherwise show both, so the key
    /// always ends with both shown or both hidden.
    pub fn toggle_sides(&mut self) {
        let show = !(self.left && self.right);
        self.left = show;
        self.right = show;
    }

    /// Shift+Tab: hide every panel, or show them all when any is hidden.
    pub fn toggle_all(&mut self) {
        let show = !self.all_shown();
        *self = Self {
            left: show,
            right: show,
            filmstrip: show,
        };
    }

    pub fn all_shown(self) -> bool {
        self.left && self.right && self.filmstrip
    }

    pub fn shown(self, side: PanelSide) -> bool {
        match side {
            PanelSide::Left => self.left,
            PanelSide::Right => self.right,
            PanelSide::Filmstrip => self.filmstrip,
        }
    }

    pub fn toggle(&mut self, side: PanelSide) {
        let flag = match side {
            PanelSide::Left => &mut self.left,
            PanelSide::Right => &mut self.right,
            PanelSide::Filmstrip => &mut self.filmstrip,
        };
        *flag = !*flag;
    }
}

/// Width of a slider label column.
pub const SLIDER_LABEL_WIDTH: f32 = 80.0;
/// Room kept for the value box after the slider, and the gaps between the three parts.
const SLIDER_VALUE_ROOM: f32 = 76.0;
/// Narrowest and widest a slider gets.
const SLIDER_WIDTH: (f32, f32) = (100.0, 640.0);

/// The width of a slider in a row `row_width` wide: whatever the label and value box leave,
/// so widening the panel gives finer control.
pub fn slider_width(row_width: f32) -> f32 {
    (row_width - SLIDER_LABEL_WIDTH - SLIDER_VALUE_ROOM).clamp(SLIDER_WIDTH.0, SLIDER_WIDTH.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_hides_both_sides_and_brings_them_back() {
        let mut p = PanelLayout::default();
        p.toggle_sides();
        assert!(!p.left && !p.right && p.filmstrip);
        p.toggle_sides();
        assert_eq!(p, PanelLayout::default());
        // One side hidden by hand: Tab shows both.
        p.toggle(PanelSide::Left);
        p.toggle_sides();
        assert!(p.left && p.right);
    }

    #[test]
    fn shift_tab_hides_every_panel_and_shows_them_all() {
        let mut p = PanelLayout::default();
        p.toggle_all();
        assert_eq!(
            p,
            PanelLayout {
                left: false,
                right: false,
                filmstrip: false
            }
        );
        p.toggle_all();
        assert!(p.all_shown());
        p.toggle(PanelSide::Filmstrip);
        assert!(!p.shown(PanelSide::Filmstrip));
        p.toggle_all();
        assert!(p.all_shown(), "any hidden panel: Shift+Tab shows them all");
    }

    #[test]
    fn layout_reads_back_and_missing_fields_default() {
        let p = PanelLayout {
            left: false,
            ..Default::default()
        };
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<PanelLayout>(&json).unwrap(), p);
        assert_eq!(
            serde_json::from_str::<PanelLayout>(r#"{"right":false}"#).unwrap(),
            PanelLayout {
                right: false,
                ..Default::default()
            }
        );
    }

    #[test]
    fn sliders_fill_the_row_within_limits() {
        assert_eq!(slider_width(320.0), 320.0 - SLIDER_LABEL_WIDTH - 76.0);
        assert!(slider_width(500.0) > slider_width(320.0));
        assert_eq!(slider_width(100.0), 100.0);
        assert_eq!(slider_width(5000.0), 640.0);
    }
}
