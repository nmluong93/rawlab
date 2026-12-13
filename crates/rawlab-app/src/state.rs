//! Editor state and UI logic that does not draw anything, so it can be unit tested.

use std::path::{Path, PathBuf};

use rawlab_core::export::{JpegSettings, Resize, export_size, output_size};
use rawlab_core::recipe::limits;
use rawlab_core::{EditRecipe, WhiteBalance};

/// Every slider in the Develop panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slider {
    Temperature,
    Tint,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Whites,
    Blacks,
}

impl Slider {
    pub const ALL: [Slider; 8] = [
        Slider::Temperature,
        Slider::Tint,
        Slider::Exposure,
        Slider::Contrast,
        Slider::Highlights,
        Slider::Shadows,
        Slider::Whites,
        Slider::Blacks,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Slider::Temperature => "Temp",
            Slider::Tint => "Tint",
            Slider::Exposure => "Exposure",
            Slider::Contrast => "Contrast",
            Slider::Highlights => "Highlights",
            Slider::Shadows => "Shadows",
            Slider::Whites => "Whites",
            Slider::Blacks => "Blacks",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Slider::Temperature => limits::TEMPERATURE,
            Slider::Tint => limits::TINT,
            Slider::Exposure => limits::EXPOSURE,
            _ => limits::TONE,
        }
    }

    /// Fine step used by keyboard nudges and the drag speed.
    pub fn step(self) -> f32 {
        match self {
            Slider::Temperature => 50.0,
            Slider::Exposure => 0.05,
            _ => 1.0,
        }
    }
}

/// The photo being edited, its recipe, and undo history.
#[derive(Debug, Clone)]
pub struct EditorState {
    recipe: EditRecipe,
    /// As-shot white balance as temperature and tint, shown when the recipe uses As Shot.
    as_shot: (f32, f32),
    undo: Vec<EditRecipe>,
    redo: Vec<EditRecipe>,
    /// Bumped on every change, so the view knows when to re-render.
    revision: u64,
}

const MAX_UNDO: usize = 200;

impl EditorState {
    pub fn new(as_shot_temp: f32, as_shot_tint: f32) -> Self {
        Self {
            recipe: EditRecipe::default(),
            as_shot: (as_shot_temp, as_shot_tint),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
        }
    }

    pub fn recipe(&self) -> &EditRecipe {
        &self.recipe
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn value(&self, s: Slider) -> f32 {
        let r = &self.recipe;
        let (temp, tint) = match r.white_balance {
            WhiteBalance::AsShot => self.as_shot,
            WhiteBalance::Custom { temperature, tint } => (temperature, tint),
        };
        match s {
            Slider::Temperature => temp,
            Slider::Tint => tint,
            Slider::Exposure => r.exposure,
            Slider::Contrast => r.contrast,
            Slider::Highlights => r.highlights,
            Slider::Shadows => r.shadows,
            Slider::Whites => r.whites,
            Slider::Blacks => r.blacks,
        }
    }

    pub fn is_as_shot(&self) -> bool {
        self.recipe.white_balance == WhiteBalance::AsShot
    }

    /// Recipe with one slider changed, clamped to its range. Pure, so callers can preview it.
    pub fn with_value(&self, s: Slider, v: f32) -> EditRecipe {
        let (lo, hi) = s.range();
        let v = v.clamp(lo, hi);
        let mut r = self.recipe.clone();
        let wb = |temp: f32, tint: f32| WhiteBalance::Custom {
            temperature: temp,
            tint,
        };
        match s {
            Slider::Temperature => r.white_balance = wb(v, self.value(Slider::Tint)),
            Slider::Tint => r.white_balance = wb(self.value(Slider::Temperature), v),
            Slider::Exposure => r.exposure = v,
            Slider::Contrast => r.contrast = v,
            Slider::Highlights => r.highlights = v,
            Slider::Shadows => r.shadows = v,
            Slider::Whites => r.whites = v,
            Slider::Blacks => r.blacks = v,
        }
        r
    }

    /// Set a slider. `begin_edit` is true for the first change of a drag, so one drag is one undo
    /// step instead of hundreds.
    pub fn set(&mut self, s: Slider, v: f32, begin_edit: bool) {
        let next = self.with_value(s, v);
        self.apply(next, begin_edit);
    }

    pub fn reset(&mut self, s: Slider) {
        let mut next = self.recipe.clone();
        match s {
            Slider::Temperature | Slider::Tint => next.white_balance = WhiteBalance::AsShot,
            Slider::Exposure => next.exposure = 0.0,
            Slider::Contrast => next.contrast = 0.0,
            Slider::Highlights => next.highlights = 0.0,
            Slider::Shadows => next.shadows = 0.0,
            Slider::Whites => next.whites = 0.0,
            Slider::Blacks => next.blacks = 0.0,
        }
        self.apply(next, true);
    }

    pub fn set_as_shot(&mut self) {
        let mut next = self.recipe.clone();
        next.white_balance = WhiteBalance::AsShot;
        self.apply(next, true);
    }

    pub fn reset_all(&mut self) {
        self.apply(EditRecipe::default(), true);
    }

    fn apply(&mut self, next: EditRecipe, begin_edit: bool) {
        if next == self.recipe {
            return;
        }
        if begin_edit {
            self.undo.push(self.recipe.clone());
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.recipe = next;
        self.revision += 1;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.recipe, prev));
            self.revision += 1;
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.recipe, next));
            self.revision += 1;
        }
    }
}

/// Size in pixels of the preview texture: the image fitted inside the view, never larger than
/// the image itself.
pub fn preview_size(view_points: (f32, f32), pixels_per_point: f32, image: (u32, u32)) -> (u32, u32) {
    let (iw, ih) = (image.0.max(1) as f32, image.1.max(1) as f32);
    let (vw, vh) = (
        view_points.0.max(1.0) * pixels_per_point,
        view_points.1.max(1.0) * pixels_per_point,
    );
    let scale = (vw / iw).min(vh / ih).min(1.0);
    (
        ((iw * scale).round() as u32).max(1),
        ((ih * scale).round() as u32).max(1),
    )
}

/// The choices in the export dialog's "Resize to fit" menu, in Lightroom's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeKind {
    WidthHeight,
    Dimensions,
    LongEdge,
    ShortEdge,
    Megapixels,
    Percentage,
}

impl ResizeKind {
    pub const ALL: [ResizeKind; 6] = [
        ResizeKind::WidthHeight,
        ResizeKind::Dimensions,
        ResizeKind::LongEdge,
        ResizeKind::ShortEdge,
        ResizeKind::Megapixels,
        ResizeKind::Percentage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ResizeKind::WidthHeight => "Width & Height",
            ResizeKind::Dimensions => "Dimensions",
            ResizeKind::LongEdge => "Long Edge",
            ResizeKind::ShortEdge => "Short Edge",
            ResizeKind::Megapixels => "Megapixels",
            ResizeKind::Percentage => "Percentage",
        }
    }

    pub fn of(r: Resize) -> Option<ResizeKind> {
        Some(match r {
            Resize::None => return None,
            Resize::WidthHeight { .. } => ResizeKind::WidthHeight,
            Resize::Dimensions { .. } => ResizeKind::Dimensions,
            Resize::LongEdge(_) => ResizeKind::LongEdge,
            Resize::ShortEdge(_) => ResizeKind::ShortEdge,
            Resize::Megapixels(_) => ResizeKind::Megapixels,
            Resize::Percentage(_) => ResizeKind::Percentage,
        })
    }

    /// The resize for this menu choice, with Lightroom's starting values.
    pub fn default_resize(self) -> Resize {
        match self {
            ResizeKind::WidthHeight => Resize::WidthHeight {
                width: 2048,
                height: 2048,
            },
            ResizeKind::Dimensions => Resize::Dimensions {
                long: 2048,
                short: 1365,
            },
            ResizeKind::LongEdge => Resize::LongEdge(2048),
            ResizeKind::ShortEdge => Resize::ShortEdge(1365),
            ResizeKind::Megapixels => Resize::Megapixels(4.0),
            ResizeKind::Percentage => Resize::Percentage(50.0),
        }
    }
}

/// Turn "Resize to fit" on or off, or switch its menu choice. Keeps the current values when the
/// choice does not change.
pub fn set_resize(current: Resize, kind: Option<ResizeKind>) -> Resize {
    match kind {
        None => Resize::None,
        Some(k) if ResizeKind::of(current) == Some(k) => current,
        Some(k) => k.default_resize(),
    }
}

/// One line for the export dialog: what the file will look like.
pub fn export_summary(settings: &JpegSettings, full_size: (u32, u32)) -> String {
    let (w, h) = output_size(full_size, settings.resize, settings.dont_enlarge);
    let limit = settings
        .limit_kb
        .map(|kb| format!(", at most {kb} KB"))
        .unwrap_or_default();
    let too_large = if export_size(full_size, settings).is_err() {
        " (too large for JPEG, max 65535 px)"
    } else {
        ""
    };
    format!("{w} x {h} px, quality {}{limit}{too_large}", settings.quality)
}

/// Toolbar text while an export runs. A size limit can take several encodes, so it says so.
pub fn export_status(file: &str, settings: &JpegSettings) -> String {
    match settings.limit_kb {
        Some(kb) => format!("Exporting {file}, finding the best quality under {kb} KB..."),
        None => format!("Exporting {file}..."),
    }
}

/// Default export location: next to the RAW, same name, `.jpg`, never overwriting a file.
pub fn default_export_path(raw: &Path) -> PathBuf {
    let dir = raw.parent().unwrap_or(Path::new("."));
    let stem = raw.file_stem().and_then(|s| s.to_str()).unwrap_or("export");
    let mut candidate = dir.join(format!("{stem}.jpg"));
    let mut n = 1;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}-{n}.jpg"));
        n += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> EditorState {
        EditorState::new(5200.0, 4.0)
    }

    #[test]
    fn as_shot_values_show_until_changed() {
        let s = state();
        assert!(s.is_as_shot());
        assert_eq!(s.value(Slider::Temperature), 5200.0);
        assert_eq!(s.value(Slider::Tint), 4.0);
    }

    #[test]
    fn moving_temperature_keeps_as_shot_tint() {
        let mut s = state();
        s.set(Slider::Temperature, 3000.0, true);
        assert_eq!(
            s.recipe().white_balance,
            WhiteBalance::Custom {
                temperature: 3000.0,
                tint: 4.0
            }
        );
        s.set_as_shot();
        assert!(s.is_as_shot());
    }

    #[test]
    fn every_slider_sets_and_resets() {
        for sl in Slider::ALL {
            let mut s = state();
            let (lo, hi) = sl.range();
            let target = lo + (hi - lo) * 0.75;
            s.set(sl, target, true);
            assert_eq!(s.value(sl), target, "{sl:?}");
            s.reset(sl);
            assert_eq!(s.value(sl), state().value(sl), "{sl:?}");
        }
    }

    #[test]
    fn values_are_clamped() {
        let mut s = state();
        s.set(Slider::Exposure, 12.0, true);
        assert_eq!(s.value(Slider::Exposure), 5.0);
        s.set(Slider::Shadows, -400.0, true);
        assert_eq!(s.value(Slider::Shadows), -100.0);
    }

    #[test]
    fn one_drag_is_one_undo_step() {
        let mut s = state();
        s.set(Slider::Exposure, 0.1, true);
        s.set(Slider::Exposure, 0.5, false);
        s.set(Slider::Exposure, 1.0, false);
        s.undo();
        assert_eq!(s.value(Slider::Exposure), 0.0);
        s.redo();
        assert_eq!(s.value(Slider::Exposure), 1.0);
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut s = state();
        s.set(Slider::Contrast, 10.0, true);
        s.undo();
        assert!(s.can_redo());
        s.set(Slider::Shadows, 5.0, true);
        assert!(!s.can_redo());
    }

    #[test]
    fn reset_all_is_undoable() {
        let mut s = state();
        s.set(Slider::Whites, 30.0, true);
        s.reset_all();
        assert_eq!(s.recipe(), &EditRecipe::default());
        s.undo();
        assert_eq!(s.value(Slider::Whites), 30.0);
    }

    #[test]
    fn unchanged_value_does_not_bump_revision() {
        let mut s = state();
        s.set(Slider::Blacks, 0.0, true);
        assert_eq!(s.revision(), 0);
        assert!(!s.can_undo());
        s.set(Slider::Blacks, -10.0, true);
        assert_eq!(s.revision(), 1);
    }

    #[test]
    fn undo_history_is_bounded() {
        let mut s = state();
        for i in 0..(MAX_UNDO + 50) {
            s.set(Slider::Exposure, (i % 2) as f32, true);
        }
        let mut steps = 0;
        while s.can_undo() {
            s.undo();
            steps += 1;
        }
        assert_eq!(steps, MAX_UNDO);
    }

    #[test]
    fn preview_fits_view_and_never_upscales() {
        assert_eq!(preview_size((800.0, 600.0), 2.0, (6000, 4000)), (1600, 1067));
        assert_eq!(preview_size((800.0, 600.0), 1.0, (400, 300)), (400, 300));
        assert_eq!(preview_size((100.0, 400.0), 1.0, (4000, 6000)), (100, 150));
    }

    #[test]
    fn export_path_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("rawlab-export-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let raw = dir.join("DSC01234.ARW");
        assert_eq!(default_export_path(&raw), dir.join("DSC01234.jpg"));
        std::fs::write(dir.join("DSC01234.jpg"), b"x").unwrap();
        assert_eq!(default_export_path(&raw), dir.join("DSC01234-1.jpg"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn resize_menu_keeps_values_until_the_choice_changes() {
        let r = Resize::LongEdge(3000);
        assert_eq!(set_resize(r, Some(ResizeKind::LongEdge)), r);
        assert_eq!(
            set_resize(r, Some(ResizeKind::Percentage)),
            Resize::Percentage(50.0)
        );
        assert_eq!(set_resize(r, None), Resize::None);
        assert_eq!(
            set_resize(Resize::None, Some(ResizeKind::ShortEdge)),
            Resize::ShortEdge(1365)
        );
        for k in ResizeKind::ALL {
            assert_eq!(ResizeKind::of(k.default_resize()), Some(k));
        }
    }

    #[test]
    fn export_summary_shows_size_quality_and_limit() {
        let mut s = JpegSettings {
            quality: 80,
            resize: Resize::LongEdge(2048),
            ..Default::default()
        };
        assert_eq!(export_summary(&s, (6000, 4000)), "2048 x 1365 px, quality 80");
        s.limit_kb = Some(500);
        assert_eq!(
            export_summary(&s, (6000, 4000)),
            "2048 x 1365 px, quality 80, at most 500 KB"
        );
        s.resize = Resize::Percentage(400.0);
        s.dont_enlarge = false;
        s.limit_kb = None;
        assert_eq!(
            export_summary(&s, (20000, 10000)),
            "80000 x 40000 px, quality 80 (too large for JPEG, max 65535 px)"
        );
    }

    #[test]
    fn export_status_mentions_the_size_limit_search() {
        let mut s = JpegSettings::default();
        assert_eq!(export_status("a.jpg", &s), "Exporting a.jpg...");
        s.limit_kb = Some(500);
        assert_eq!(
            export_status("a.jpg", &s),
            "Exporting a.jpg, finding the best quality under 500 KB..."
        );
    }
}
