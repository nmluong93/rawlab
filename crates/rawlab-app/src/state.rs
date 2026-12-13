//! Editor state and UI logic that does not draw anything, so it can be unit tested.

use std::path::{Path, PathBuf};

use rawlab_core::export::{JpegSettings, Resize, export_size, output_size};
use rawlab_core::recipe::{HSL_BANDS, limits};
use rawlab_core::{CurvePoint, EditRecipe, ToneCurve, WhiteBalance};

/// A parametric tone curve control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveParam {
    Highlights,
    Lights,
    Darks,
    Shadows,
    SplitShadows,
    SplitMidtones,
    SplitHighlights,
}

/// Which property of a color mixer range a slider changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HslChannel {
    Hue,
    Saturation,
    Luminance,
}

impl HslChannel {
    pub const ALL: [HslChannel; 3] = [HslChannel::Hue, HslChannel::Saturation, HslChannel::Luminance];

    pub fn label(self) -> &'static str {
        match self {
            HslChannel::Hue => "Hue",
            HslChannel::Saturation => "Saturation",
            HslChannel::Luminance => "Luminance",
        }
    }
}

/// Which point curve the curve editor shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveChannel {
    Rgb,
    Red,
    Green,
    Blue,
}

impl CurveChannel {
    pub const ALL: [CurveChannel; 4] = [
        CurveChannel::Rgb,
        CurveChannel::Red,
        CurveChannel::Green,
        CurveChannel::Blue,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CurveChannel::Rgb => "RGB",
            CurveChannel::Red => "Red",
            CurveChannel::Green => "Green",
            CurveChannel::Blue => "Blue",
        }
    }

    fn points(self, c: &ToneCurve) -> &Vec<CurvePoint> {
        match self {
            CurveChannel::Rgb => &c.point,
            CurveChannel::Red => &c.red,
            CurveChannel::Green => &c.green,
            CurveChannel::Blue => &c.blue,
        }
    }

    fn points_mut(self, c: &mut ToneCurve) -> &mut Vec<CurvePoint> {
        match self {
            CurveChannel::Rgb => &mut c.point,
            CurveChannel::Red => &mut c.red,
            CurveChannel::Green => &mut c.green,
            CurveChannel::Blue => &mut c.blue,
        }
    }
}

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
    Texture,
    Clarity,
    Dehaze,
    Vibrance,
    Saturation,
    Curve(CurveParam),
    /// Color mixer: range index into `HSL_BANDS`, and the property.
    Hsl(usize, HslChannel),
}

impl Slider {
    /// Whether the slider needs the Texture, Clarity and Dehaze guides, which are built on the
    /// GPU the first time they are used.
    pub fn needs_guides(self) -> bool {
        matches!(self, Slider::Texture | Slider::Clarity | Slider::Dehaze)
    }

    /// The Basic panel: white balance and tone.
    pub const BASIC: [Slider; 8] = [
        Slider::Temperature,
        Slider::Tint,
        Slider::Exposure,
        Slider::Contrast,
        Slider::Highlights,
        Slider::Shadows,
        Slider::Whites,
        Slider::Blacks,
    ];

    /// The Presence section of the Basic panel, in Lightroom's order.
    pub const PRESENCE: [Slider; 5] = [
        Slider::Texture,
        Slider::Clarity,
        Slider::Dehaze,
        Slider::Vibrance,
        Slider::Saturation,
    ];

    /// Tone curve region sliders, in Lightroom's order.
    pub const CURVE_REGIONS: [Slider; 4] = [
        Slider::Curve(CurveParam::Highlights),
        Slider::Curve(CurveParam::Lights),
        Slider::Curve(CurveParam::Darks),
        Slider::Curve(CurveParam::Shadows),
    ];

    /// Tone curve split points.
    pub const CURVE_SPLITS: [Slider; 3] = [
        Slider::Curve(CurveParam::SplitShadows),
        Slider::Curve(CurveParam::SplitMidtones),
        Slider::Curve(CurveParam::SplitHighlights),
    ];

    /// The color mixer sliders for one property, one per color range.
    pub fn hsl(channel: HslChannel) -> [Slider; 8] {
        std::array::from_fn(|i| Slider::Hsl(i, channel))
    }

    /// Every slider (used by tests to check each one maps to the recipe).
    #[cfg(test)]
    pub fn every() -> Vec<Slider> {
        let mut v: Vec<Slider> = Self::BASIC.into();
        v.extend(Self::PRESENCE);
        v.extend(Self::CURVE_REGIONS);
        v.extend(Self::CURVE_SPLITS);
        for ch in HslChannel::ALL {
            v.extend(Self::hsl(ch));
        }
        v
    }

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
            Slider::Texture => "Texture",
            Slider::Clarity => "Clarity",
            Slider::Dehaze => "Dehaze",
            Slider::Vibrance => "Vibrance",
            Slider::Saturation => "Saturation",
            Slider::Curve(p) => match p {
                CurveParam::Highlights => "Highlights",
                CurveParam::Lights => "Lights",
                CurveParam::Darks => "Darks",
                CurveParam::Shadows => "Shadows",
                CurveParam::SplitShadows => "Shadow split",
                CurveParam::SplitMidtones => "Midtone split",
                CurveParam::SplitHighlights => "Highlight split",
            },
            Slider::Hsl(i, _) => HSL_BANDS[i],
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Slider::Temperature => limits::TEMPERATURE,
            Slider::Tint => limits::TINT,
            Slider::Exposure => limits::EXPOSURE,
            Slider::Curve(
                CurveParam::SplitShadows | CurveParam::SplitMidtones | CurveParam::SplitHighlights,
            ) => limits::SPLIT,
            _ => limits::TONE,
        }
    }

    /// Value after a reset (double-click). White balance resets to As Shot separately.
    fn default_value(self) -> f32 {
        let d = ToneCurve::default();
        match self {
            Slider::Curve(CurveParam::SplitShadows) => d.split_shadows,
            Slider::Curve(CurveParam::SplitMidtones) => d.split_midtones,
            Slider::Curve(CurveParam::SplitHighlights) => d.split_highlights,
            _ => 0.0,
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

    /// A state that starts from `recipe` with no undo history (tests replaying UI gestures).
    #[cfg(test)]
    pub fn with_recipe_for_test(mut self, recipe: EditRecipe) -> Self {
        self.recipe = recipe;
        self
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
            Slider::Texture => r.texture,
            Slider::Clarity => r.clarity,
            Slider::Dehaze => r.dehaze,
            Slider::Vibrance => r.vibrance,
            Slider::Saturation => r.saturation,
            Slider::Curve(p) => curve_value(&r.tone_curve, p),
            Slider::Hsl(i, ch) => {
                let b = r.hsl[i];
                match ch {
                    HslChannel::Hue => b.hue,
                    HslChannel::Saturation => b.saturation,
                    HslChannel::Luminance => b.luminance,
                }
            }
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
            Slider::Texture => r.texture = v,
            Slider::Clarity => r.clarity = v,
            Slider::Dehaze => r.dehaze = v,
            Slider::Vibrance => r.vibrance = v,
            Slider::Saturation => r.saturation = v,
            Slider::Curve(p) => *curve_field(&mut r.tone_curve, p) = v,
            Slider::Hsl(i, ch) => {
                let b = &mut r.hsl[i];
                match ch {
                    HslChannel::Hue => b.hue = v,
                    HslChannel::Saturation => b.saturation = v,
                    HslChannel::Luminance => b.luminance = v,
                }
            }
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
        let next = match s {
            Slider::Temperature | Slider::Tint => {
                let mut next = self.recipe.clone();
                next.white_balance = WhiteBalance::AsShot;
                next
            }
            _ => self.with_value(s, s.default_value()),
        };
        self.apply(next, true);
    }

    pub fn curve_points(&self, ch: CurveChannel) -> &[CurvePoint] {
        ch.points(&self.recipe.tone_curve)
    }

    /// Replace one point curve. `begin_edit` as in [`EditorState::set`].
    pub fn set_curve_points(&mut self, ch: CurveChannel, points: Vec<CurvePoint>, begin_edit: bool) {
        let mut next = self.recipe.clone();
        *ch.points_mut(&mut next.tone_curve) = points;
        self.apply(next, begin_edit);
    }

    /// Reset one point curve to a straight line.
    pub fn reset_curve(&mut self, ch: CurveChannel) {
        let linear = ch.points(&ToneCurve::default()).clone();
        self.set_curve_points(ch, linear, true);
    }

    /// Reset the whole color mixer.
    pub fn reset_hsl(&mut self) {
        let mut next = self.recipe.clone();
        next.hsl = EditRecipe::default().hsl;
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

fn curve_value(c: &ToneCurve, p: CurveParam) -> f32 {
    match p {
        CurveParam::Highlights => c.highlights,
        CurveParam::Lights => c.lights,
        CurveParam::Darks => c.darks,
        CurveParam::Shadows => c.shadows,
        CurveParam::SplitShadows => c.split_shadows,
        CurveParam::SplitMidtones => c.split_midtones,
        CurveParam::SplitHighlights => c.split_highlights,
    }
}

fn curve_field(c: &mut ToneCurve, p: CurveParam) -> &mut f32 {
    match p {
        CurveParam::Highlights => &mut c.highlights,
        CurveParam::Lights => &mut c.lights,
        CurveParam::Darks => &mut c.darks,
        CurveParam::Shadows => &mut c.shadows,
        CurveParam::SplitShadows => &mut c.split_shadows,
        CurveParam::SplitMidtones => &mut c.split_midtones,
        CurveParam::SplitHighlights => &mut c.split_highlights,
    }
}

/// How close (in curve units, 0..255) two points may get on the x axis.
const MIN_POINT_GAP: f32 = 2.0;

/// Add a point to a curve, keeping the points sorted by x. Returns the new points and the
/// index of the added point. A click right on top of an existing point selects it instead.
pub fn add_curve_point(points: &[CurvePoint], x: f32, y: f32) -> (Vec<CurvePoint>, usize) {
    let (x, y) = (x.clamp(0.0, 255.0), y.clamp(0.0, 255.0));
    if let Some(i) = points.iter().position(|p| (p.x - x).abs() < MIN_POINT_GAP) {
        return (points.to_vec(), i);
    }
    let i = points.partition_point(|p| p.x < x);
    let mut v = points.to_vec();
    v.insert(i, CurvePoint { x, y });
    (v, i)
}

/// Move point `i`. Points keep their order: x stays between the neighbours. The first and last
/// points move only up and down.
pub fn move_curve_point(points: &[CurvePoint], i: usize, x: f32, y: f32) -> Vec<CurvePoint> {
    let mut v = points.to_vec();
    let Some(p) = v.get(i).copied() else { return v };
    let last = v.len() - 1;
    let x = if i == 0 || i == last {
        p.x
    } else {
        x.clamp(v[i - 1].x + MIN_POINT_GAP, v[i + 1].x - MIN_POINT_GAP)
    };
    v[i] = CurvePoint {
        x,
        y: y.clamp(0.0, 255.0),
    };
    v
}

/// Remove point `i`. The first and last points stay.
pub fn remove_curve_point(points: &[CurvePoint], i: usize) -> Vec<CurvePoint> {
    let mut v = points.to_vec();
    if i > 0 && i + 1 < v.len() {
        v.remove(i);
    }
    v
}

/// The point within `radius` (curve units) of (x, y), nearest first.
pub fn nearest_curve_point(points: &[CurvePoint], x: f32, y: f32, radius: f32) -> Option<usize> {
    points
        .iter()
        .enumerate()
        .map(|(i, p)| (i, (p.x - x).hypot(p.y - y)))
        .filter(|(_, d)| *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The curve to draw in the editor for one channel, as 256 output values (0..255). The RGB view
/// includes the parametric sliders, because they shape the same master curve.
pub fn curve_display(curve: &ToneCurve, ch: CurveChannel) -> Vec<f32> {
    let mut only = ToneCurve::default();
    match ch {
        CurveChannel::Rgb => {
            only = ToneCurve {
                red: only.red,
                green: only.green,
                blue: only.blue,
                ..curve.clone()
            }
        }
        _ => *ch.points_mut(&mut only) = ch.points(curve).clone(),
    }
    let c = match ch {
        CurveChannel::Green => 1,
        CurveChannel::Blue => 2,
        _ => 0,
    };
    rawlab_core::curve::bake(&only)
        .iter()
        .map(|e| e[c] * 255.0)
        .collect()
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
        for sl in Slider::every() {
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
    fn slider_lists_cover_every_control_once() {
        let all = Slider::every();
        assert_eq!(all.len(), 8 + 5 + 4 + 3 + 24);
        for (i, a) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(a), "{a:?} listed twice");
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

    #[test]
    fn presence_and_mixer_sliders_map_to_the_recipe() {
        let mut s = state();
        s.set(Slider::Texture, 12.0, true);
        s.set(Slider::Clarity, -35.0, true);
        s.set(Slider::Dehaze, 60.0, true);
        s.set(Slider::Vibrance, 40.0, true);
        s.set(Slider::Saturation, -20.0, true);
        s.set(Slider::Hsl(1, HslChannel::Hue), 15.0, true);
        s.set(Slider::Hsl(5, HslChannel::Luminance), -30.0, true);
        s.set(Slider::Curve(CurveParam::Lights), 25.0, true);
        s.set(Slider::Curve(CurveParam::SplitMidtones), 60.0, true);
        let r = s.recipe();
        assert_eq!((r.vibrance, r.saturation), (40.0, -20.0));
        assert_eq!((r.texture, r.clarity, r.dehaze), (12.0, -35.0, 60.0));
        assert_eq!(r.hsl[1].hue, 15.0);
        assert_eq!(r.hsl[5].luminance, -30.0);
        assert_eq!(r.hsl[5].hue, 0.0);
        assert_eq!(r.tone_curve.lights, 25.0);
        assert_eq!(r.tone_curve.split_midtones, 60.0);
        assert_eq!(Slider::Hsl(4, HslChannel::Saturation).label(), "Aqua");
    }

    #[test]
    fn split_sliders_reset_to_their_defaults() {
        let mut s = state();
        let sl = Slider::Curve(CurveParam::SplitHighlights);
        s.set(sl, 80.0, true);
        s.reset(sl);
        assert_eq!(s.value(sl), 75.0);
        assert_eq!(sl.range(), limits::SPLIT);
    }

    #[test]
    fn reset_color_mixer_clears_every_range() {
        let mut s = state();
        s.set(Slider::Hsl(0, HslChannel::Hue), 50.0, true);
        s.set(Slider::Hsl(7, HslChannel::Saturation), -50.0, true);
        s.reset_hsl();
        assert_eq!(s.recipe().hsl, EditRecipe::default().hsl);
        s.undo();
        assert_eq!(s.value(Slider::Hsl(7, HslChannel::Saturation)), -50.0);
    }

    fn pts(v: &[(f32, f32)]) -> Vec<CurvePoint> {
        v.iter().map(|&(x, y)| CurvePoint { x, y }).collect()
    }

    #[test]
    fn curve_points_add_in_order_and_select_existing() {
        let line = pts(&[(0.0, 0.0), (255.0, 255.0)]);
        let (v, i) = add_curve_point(&line, 128.0, 150.0);
        assert_eq!(i, 1);
        assert_eq!(v, pts(&[(0.0, 0.0), (128.0, 150.0), (255.0, 255.0)]));
        let (v2, i2) = add_curve_point(&v, 129.0, 20.0);
        assert_eq!((v2, i2), (v.clone(), 1));
        let (v3, _) = add_curve_point(&v, 400.0, -9.0);
        assert_eq!(v3.len(), 3, "x=255 is taken by the end point");
    }

    #[test]
    fn curve_points_move_within_neighbours_and_ends_stay_put() {
        let v = pts(&[(0.0, 0.0), (100.0, 100.0), (200.0, 200.0), (255.0, 255.0)]);
        let m = move_curve_point(&v, 1, 250.0, 300.0);
        assert_eq!(m[1], CurvePoint { x: 198.0, y: 255.0 });
        let m = move_curve_point(&v, 0, 50.0, 30.0);
        assert_eq!(m[0], CurvePoint { x: 0.0, y: 30.0 });
        assert_eq!(move_curve_point(&v, 9, 1.0, 1.0), v);
    }

    #[test]
    fn curve_end_points_cannot_be_removed() {
        let v = pts(&[(0.0, 0.0), (100.0, 120.0), (255.0, 255.0)]);
        assert_eq!(remove_curve_point(&v, 1).len(), 2);
        assert_eq!(remove_curve_point(&v, 0), v);
        assert_eq!(remove_curve_point(&v, 2), v);
    }

    #[test]
    fn nearest_curve_point_respects_radius() {
        let v = pts(&[(0.0, 0.0), (100.0, 120.0), (255.0, 255.0)]);
        assert_eq!(nearest_curve_point(&v, 104.0, 118.0, 8.0), Some(1));
        assert_eq!(nearest_curve_point(&v, 150.0, 150.0, 8.0), None);
    }

    #[test]
    fn curve_edits_are_undoable_and_reset_to_a_line() {
        let mut s = state();
        let (v, i) = add_curve_point(s.curve_points(CurveChannel::Red), 128.0, 160.0);
        s.set_curve_points(CurveChannel::Red, v.clone(), true);
        s.set_curve_points(CurveChannel::Red, move_curve_point(&v, i, 128.0, 170.0), false);
        assert_eq!(s.curve_points(CurveChannel::Red)[1].y, 170.0);
        assert_eq!(s.curve_points(CurveChannel::Rgb).len(), 2);
        s.undo();
        assert_eq!(
            s.curve_points(CurveChannel::Red).len(),
            2,
            "one drag is one undo step"
        );
        s.redo();
        s.reset_curve(CurveChannel::Red);
        assert_eq!(s.recipe().tone_curve, ToneCurve::default());
    }

    #[test]
    fn curve_display_shows_the_selected_channel() {
        let c = ToneCurve {
            blue: pts(&[(0.0, 0.0), (128.0, 180.0), (255.0, 255.0)]),
            lights: 50.0,
            ..Default::default()
        };
        let blue = curve_display(&c, CurveChannel::Blue);
        let red = curve_display(&c, CurveChannel::Red);
        let rgb = curve_display(&c, CurveChannel::Rgb);
        assert_eq!(blue.len(), 256);
        assert!(blue[128] > 170.0);
        assert!((red[128] - 128.0).abs() < 0.5, "red view ignores other curves");
        assert!(rgb[160] > 162.0, "RGB view includes the parametric sliders");
    }

    #[test]
    fn only_local_sliders_need_guides() {
        let local: Vec<_> = Slider::every().into_iter().filter(|s| s.needs_guides()).collect();
        assert_eq!(local, vec![Slider::Texture, Slider::Clarity, Slider::Dehaze]);
    }
}
