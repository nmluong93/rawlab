//! The Spot Removal tool: placing spots with a click, picking a source for them, moving a
//! spot or its source, and the settings new spots get. Points are on the upright, uncropped
//! photo (0..1), like the spots themselves; `aspect` is its width / height.

use rawlab_core::recipe::{MAX_SPOTS, Spot, SpotMode, spot_limits};

/// The part of a spot the pointer can grab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotPart {
    /// The circle being covered.
    Spot,
    /// The circle its pixels come from.
    Source,
}

/// A drag on the photo while the tool is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotDrag {
    pub index: usize,
    pub part: SpotPart,
    /// The pointer's offset from the dragged part when the drag began. The part follows the
    /// pointer minus this offset, so after being held at the photo's edge it is back under the
    /// pointer as soon as the pointer returns.
    pub grab: [f32; 2],
    /// The spot has moved in this drag (so further moves join its History step).
    pub moved: bool,
}

/// The tool's state.
#[derive(Debug, Clone, PartialEq)]
pub struct SpotTool {
    pub active: bool,
    pub selected: Option<usize>,
    /// What a new spot gets: Heal or Clone, radius (photo heights), feather, opacity.
    pub mode: SpotMode,
    pub size: f32,
    pub feather: f32,
    pub opacity: f32,
    pub drag: Option<SpotDrag>,
}

impl Default for SpotTool {
    fn default() -> Self {
        let d = Spot::default();
        Self {
            active: false,
            selected: None,
            mode: d.mode,
            size: d.radius,
            feather: d.feather,
            opacity: d.opacity,
            drag: None,
        }
    }
}

impl SpotTool {
    /// Forget the selection and any drag (another photo was opened).
    pub fn photo_changed(&mut self) {
        self.selected = None;
        self.drag = None;
    }

    /// Keep the selection pointing at a spot that exists (after undo or a delete).
    pub fn fit(&mut self, count: usize) {
        if self.selected.is_some_and(|i| i >= count) {
            self.selected = count.checked_sub(1);
        }
    }

    /// A new spot at `at`, with this tool's settings and a source picked beside it.
    pub fn new_spot(&self, at: [f32; 2], aspect: f32) -> Spot {
        Spot {
            mode: self.mode,
            at,
            source: auto_source(at, self.size, aspect),
            radius: self.size,
            feather: self.feather,
            opacity: self.opacity,
        }
        .clamped()
    }

    /// `[` and `]`: a smaller or larger size, for the selected spot and new ones. Steps from
    /// `from` (the selected spot's radius) when given, else from the tool's size, and keeps
    /// the result as the size of new spots. Returns the new size.
    pub fn step_size(&mut self, from: Option<f32>, larger: bool) -> f32 {
        let f = if larger { 1.25 } else { 0.8 };
        let base = from.unwrap_or(self.size);
        self.size = (base * f).clamp(spot_limits::RADIUS.0, spot_limits::RADIUS.1);
        self.size
    }
}

/// Whether another spot may be added.
pub fn can_add_spot(spots: &[Spot]) -> bool {
    spots.len() < MAX_SPOTS
}

/// A source for a spot at `at`: two and a half radii away, in the first direction (right,
/// left, below, above, then the diagonals) where the whole source circle is on the photo.
/// Falls back to the right. The user can drag it somewhere better.
pub fn auto_source(at: [f32; 2], radius: f32, aspect: f32) -> [f32; 2] {
    let step = 2.5 * radius;
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let dirs = [
        [1.0, 0.0],
        [-1.0, 0.0],
        [0.0, 1.0],
        [0.0, -1.0],
        [s, s],
        [-s, s],
        [s, -s],
        [-s, -s],
    ];
    let candidate = |d: [f32; 2]| [at[0] + d[0] * step / aspect, at[1] + d[1] * step];
    let fits = |p: [f32; 2]| {
        let rx = radius / aspect;
        p[0] - rx >= 0.0 && p[0] + rx <= 1.0 && p[1] - radius >= 0.0 && p[1] + radius <= 1.0
    };
    dirs.into_iter()
        .map(candidate)
        .find(|&p| fits(p))
        .unwrap_or_else(|| candidate(dirs[0]))
}

/// The spot part under `p`: the selected spot's parts first, then the others, newest on top.
/// A source can only be grabbed on the selected spot, since only its source is drawn.
/// `slack` widens each circle (photo heights), so small spots are easy to grab.
pub fn hit_spot(
    spots: &[Spot],
    selected: Option<usize>,
    p: [f32; 2],
    aspect: f32,
    slack: f32,
) -> Option<(usize, SpotPart)> {
    let inside = |c: [f32; 2], r: f32| ((p[0] - c[0]) * aspect).hypot(p[1] - c[1]) <= r + slack;
    if let Some(i) = selected
        && let Some(s) = spots.get(i)
    {
        if inside(s.at, s.radius) {
            return Some((i, SpotPart::Spot));
        }
        if inside(s.source, s.radius) {
            return Some((i, SpotPart::Source));
        }
    }
    spots
        .iter()
        .enumerate()
        .rev()
        .find(|(_, s)| inside(s.at, s.radius))
        .map(|(i, _)| (i, SpotPart::Spot))
}

/// Where `part` of `spot` is.
pub fn part_at(spot: &Spot, part: SpotPart) -> [f32; 2] {
    match part {
        SpotPart::Spot => spot.at,
        SpotPart::Source => spot.source,
    }
}

/// `spot` with `part` dragged to the pointer at `p`, `grab` being the pointer's offset from
/// the part when the drag began ([`SpotDrag::grab`]). Clamped like any spot.
pub fn drag_part(spot: &Spot, part: SpotPart, p: [f32; 2], grab: [f32; 2]) -> Spot {
    let to = [p[0] - grab[0], p[1] - grab[1]];
    let mut s = *spot;
    match part {
        SpotPart::Spot => s.at = to,
        SpotPart::Source => s.source = to,
    }
    s.clamped()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(at: [f32; 2], source: [f32; 2]) -> Spot {
        Spot {
            at,
            source,
            radius: 0.05,
            ..Spot::default()
        }
    }

    #[test]
    fn the_source_goes_beside_the_spot_and_stays_on_the_photo() {
        let s = auto_source([0.5, 0.5], 0.05, 1.0);
        assert!((s[0] - 0.625).abs() < 1e-6 && s[1] == 0.5, "to the right: {s:?}");
        let s = auto_source([0.95, 0.5], 0.05, 1.0);
        assert!(s[0] < 0.95, "at the right edge it goes left: {s:?}");
        let s = auto_source([0.95, 0.5], 0.05, 2.0);
        assert!(
            (s[0] - 0.8875).abs() < 1e-6,
            "steps are round in pixels on a wide photo: {s:?}"
        );
        let s = auto_source([0.5, 0.5], 0.25, 1.0);
        assert_eq!(s, [1.125, 0.5], "nowhere fits: to the right anyway");
    }

    #[test]
    fn new_spots_take_the_tool_settings() {
        let tool = SpotTool {
            mode: SpotMode::Clone,
            size: 0.03,
            feather: 0.2,
            opacity: 0.7,
            ..SpotTool::default()
        };
        let s = tool.new_spot([0.4, 0.4], 1.5);
        assert_eq!(
            (s.mode, s.radius, s.feather, s.opacity),
            (SpotMode::Clone, 0.03, 0.2, 0.7)
        );
        assert_eq!(s.at, [0.4, 0.4]);
        assert_ne!(s.source, s.at);
    }

    #[test]
    fn the_selected_spot_and_its_source_are_grabbed_first() {
        let spots = vec![spot([0.3, 0.3], [0.5, 0.3]), spot([0.32, 0.3], [0.3, 0.6])];
        // Overlapping spots: the newest is on top, unless the other one is selected.
        assert_eq!(
            hit_spot(&spots, None, [0.31, 0.3], 1.0, 0.0),
            Some((1, SpotPart::Spot))
        );
        assert_eq!(
            hit_spot(&spots, Some(0), [0.31, 0.3], 1.0, 0.0),
            Some((0, SpotPart::Spot))
        );
        // Only the selected spot's source can be grabbed.
        assert_eq!(hit_spot(&spots, None, [0.5, 0.3], 1.0, 0.0), None);
        assert_eq!(
            hit_spot(&spots, Some(0), [0.5, 0.3], 1.0, 0.0),
            Some((0, SpotPart::Source))
        );
        // Slack makes a small spot easier to hit.
        assert_eq!(hit_spot(&spots, None, [0.28, 0.37], 1.0, 0.0), None);
        assert_eq!(
            hit_spot(&spots, None, [0.28, 0.37], 1.0, 0.03),
            Some((0, SpotPart::Spot))
        );
    }

    #[test]
    fn moving_a_part_leaves_the_other_where_it_was() {
        let s = spot([0.3, 0.3], [0.5, 0.3]);
        // Grabbed 0.01 right of the spot's centre, pointer moved to 0.41.
        let m = drag_part(&s, SpotPart::Spot, [0.41, 0.3], [0.01, 0.0]);
        assert!((m.at[0] - 0.4).abs() < 1e-6 && m.source == s.source);
        let m = drag_part(&s, SpotPart::Source, [0.5, 0.5], [0.0, 0.0]);
        assert!(m.at == s.at && (m.source[1] - 0.5).abs() < 1e-6);
        assert_eq!(part_at(&m, SpotPart::Source), m.source);
    }

    #[test]
    fn a_part_dragged_past_the_edge_and_back_is_under_the_pointer_again() {
        let s = spot([0.5, 0.5], [0.7, 0.5]);
        let grab = [0.02, 0.0];
        // Spots may hang off the photo by up to half of it; further out they are clamped.
        let held = drag_part(&s, SpotPart::Spot, [3.0, 0.5], grab);
        assert!(held.at[0] <= 1.5, "clamped");
        let back = drag_part(&held, SpotPart::Spot, [0.52, 0.5], grab);
        assert!((back.at[0] - 0.5).abs() < 1e-6, "{:?}", back.at);
    }

    #[test]
    fn size_steps_stay_in_range_and_the_selection_fits() {
        let mut t = SpotTool {
            size: spot_limits::RADIUS.1,
            ..SpotTool::default()
        };
        assert_eq!(t.step_size(None, true), spot_limits::RADIUS.1);
        assert!(t.step_size(None, false) < spot_limits::RADIUS.1);
        t.selected = Some(4);
        t.fit(2);
        assert_eq!(t.selected, Some(1));
        t.fit(0);
        assert_eq!(t.selected, None);
        assert!(can_add_spot(&[]));
        assert!(!can_add_spot(&vec![Spot::default(); MAX_SPOTS]));
    }

    #[test]
    fn size_steps_start_from_the_selected_spot() {
        let mut t = SpotTool {
            size: 0.03,
            ..SpotTool::default()
        };
        let size = t.step_size(Some(0.08), true);
        assert!((size - 0.1).abs() < 1e-6, "{size}");
        assert!((t.size - 0.1).abs() < 1e-6, "new spots use the stepped size");
        assert!((t.step_size(None, false) - 0.08).abs() < 1e-6);
    }
}
