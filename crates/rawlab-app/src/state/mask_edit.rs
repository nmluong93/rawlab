//! The Masks tool: making linear and radial gradients by dragging on the photo, painting
//! brush masks, moving a gradient's handles, and the mask settings sliders. Points are on the
//! upright, uncropped photo (0..1), like the masks themselves; `aspect` is its width / height.

use rawlab_core::recipe::{AiTarget, Dab, LocalAmounts, MAX_MASKS, Mask, MaskShape, mask_limits};

/// A mask setting slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskParam {
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Texture,
    Clarity,
    Dehaze,
    Temperature,
    Tint,
    Saturation,
}

impl MaskParam {
    pub const ALL: [MaskParam; 10] = [
        MaskParam::Exposure,
        MaskParam::Contrast,
        MaskParam::Highlights,
        MaskParam::Shadows,
        MaskParam::Texture,
        MaskParam::Clarity,
        MaskParam::Dehaze,
        MaskParam::Temperature,
        MaskParam::Tint,
        MaskParam::Saturation,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MaskParam::Exposure => "Exposure",
            MaskParam::Contrast => "Contrast",
            MaskParam::Highlights => "Highlights",
            MaskParam::Shadows => "Shadows",
            MaskParam::Texture => "Texture",
            MaskParam::Clarity => "Clarity",
            MaskParam::Dehaze => "Dehaze",
            MaskParam::Temperature => "Temp",
            MaskParam::Tint => "Tint",
            MaskParam::Saturation => "Saturation",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            MaskParam::Exposure => mask_limits::EXPOSURE,
            _ => mask_limits::AMOUNT,
        }
    }

    pub fn decimals(self) -> usize {
        if self == MaskParam::Exposure { 2 } else { 0 }
    }

    /// The one place a mask slider maps to its field.
    pub fn field(self, a: &mut LocalAmounts) -> &mut f32 {
        match self {
            MaskParam::Exposure => &mut a.exposure,
            MaskParam::Contrast => &mut a.contrast,
            MaskParam::Highlights => &mut a.highlights,
            MaskParam::Shadows => &mut a.shadows,
            MaskParam::Texture => &mut a.texture,
            MaskParam::Clarity => &mut a.clarity,
            MaskParam::Dehaze => &mut a.dehaze,
            MaskParam::Temperature => &mut a.temperature,
            MaskParam::Tint => &mut a.tint,
            MaskParam::Saturation => &mut a.saturation,
        }
    }

    pub fn get(self, a: &LocalAmounts) -> f32 {
        let mut copy = *a;
        *self.field(&mut copy)
    }
}

/// What a drag on the photo does while the Masks tool is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaskMode {
    /// Move the selected gradient's handles.
    #[default]
    Edit,
    /// Draw a new linear gradient.
    NewLinear,
    /// Draw a new radial gradient from its centre.
    NewRadial,
    /// Paint into the selected brush mask.
    Paint,
}

/// A gradient handle the pointer can grab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskHandle {
    LinearStart,
    LinearEnd,
    RadialCentre,
}

/// Brush settings, kept between masks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushSettings {
    /// Radius in photo heights.
    pub size: f32,
    pub feather: f32,
    pub flow: f32,
    pub erase: bool,
}

impl Default for BrushSettings {
    fn default() -> Self {
        Self {
            size: 0.05,
            feather: 0.5,
            flow: 1.0,
            erase: false,
        }
    }
}

/// A drag in progress on the photo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaskDrag {
    /// Drawing a new gradient from `start`.
    Create { start: [f32; 2] },
    /// Moving a handle; `last` is the previous pointer point.
    Move { handle: MaskHandle, last: [f32; 2] },
    /// Painting; `last` is where the previous dab went.
    Paint { last: [f32; 2] },
}

/// The Masks tool's state (not part of the recipe).
#[derive(Debug, Clone, Default)]
pub struct MaskTool {
    pub active: bool,
    pub selected: Option<usize>,
    pub mode: MaskMode,
    pub brush: BrushSettings,
    pub drag: Option<MaskDrag>,
    /// Show every mask's outline, not only the selected one's.
    pub show_all: bool,
    /// An AI mask the user asked for, for the app to start.
    pub ai_request: Option<AiTarget>,
    /// The AI mask being found now.
    pub ai_running: Option<AiTarget>,
}

impl MaskTool {
    /// Forget the selection and any drag (another photo was opened).
    pub fn photo_changed(&mut self) {
        self.selected = None;
        self.drag = None;
        self.mode = MaskMode::Edit;
    }

    /// Keep the selection pointing at a mask that exists (after undo or a delete).
    pub fn fit(&mut self, count: usize) {
        if self.selected.is_some_and(|i| i >= count) {
            self.selected = count.checked_sub(1);
        }
    }
}

/// Whether another mask may be added.
pub fn can_add_mask(masks: &[Mask]) -> bool {
    masks.len() < MAX_MASKS
}

/// A new mask named after its kind, numbered when one of that kind exists.
pub fn new_mask(shape: MaskShape, masks: &[Mask]) -> Mask {
    let kind = shape.kind_label();
    let same = masks.iter().filter(|m| m.shape.kind_label() == kind).count();
    Mask {
        refine: Default::default(),
        name: if same == 0 {
            kind.to_string()
        } else {
            format!("{kind} {}", same + 1)
        },
        shape,
        amounts: LocalAmounts {
            // A new mask starts with an effect, so it shows where it applies.
            exposure: 0.5,
            ..LocalAmounts::default()
        },
    }
}

/// The linear gradient drawn from `start` to `end`.
pub fn linear_from_drag(start: [f32; 2], end: [f32; 2]) -> MaskShape {
    MaskShape::Linear { start, end }
}

/// The radial gradient drawn from its centre to `corner`, at least a little round.
pub fn radial_from_drag(centre: [f32; 2], corner: [f32; 2], aspect: f32) -> MaskShape {
    let min = 0.02;
    MaskShape::Radial {
        centre,
        radius: [
            ((corner[0] - centre[0]).abs() * aspect).max(min),
            (corner[1] - centre[1]).abs().max(min),
        ],
        angle: 0.0,
        feather: 0.5,
        invert: false,
    }
}

/// Where each handle of a gradient is drawn.
pub fn mask_handles(shape: &MaskShape) -> Vec<(MaskHandle, [f32; 2])> {
    match shape {
        MaskShape::Linear { start, end } => {
            vec![(MaskHandle::LinearStart, *start), (MaskHandle::LinearEnd, *end)]
        }
        MaskShape::Radial { centre, .. } => vec![(MaskHandle::RadialCentre, *centre)],
        MaskShape::Brush { .. } | MaskShape::Ai { .. } => Vec::new(),
    }
}

/// The handle within `tolerance` photo heights of `p`, nearest first.
pub fn hit_mask_handle(shape: &MaskShape, p: [f32; 2], aspect: f32, tolerance: f32) -> Option<MaskHandle> {
    mask_handles(shape)
        .into_iter()
        .map(|(h, at)| (h, distance(at, p, aspect)))
        .filter(|(_, d)| *d <= tolerance)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(h, _)| h)
}

/// The shape with `handle` moved by `delta`.
pub fn move_handle(shape: &MaskShape, handle: MaskHandle, delta: [f32; 2]) -> MaskShape {
    let add = |p: [f32; 2]| [p[0] + delta[0], p[1] + delta[1]];
    let mut s = shape.clone();
    match (&mut s, handle) {
        (MaskShape::Linear { start, .. }, MaskHandle::LinearStart) => *start = add(*start),
        (MaskShape::Linear { end, .. }, MaskHandle::LinearEnd) => *end = add(*end),
        (MaskShape::Radial { centre, .. }, MaskHandle::RadialCentre) => *centre = add(*centre),
        _ => {}
    }
    s
}

/// Distance between two photo points, in photo heights.
fn distance(a: [f32; 2], b: [f32; 2], aspect: f32) -> f32 {
    (((a[0] - b[0]) * aspect).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Dabs for a brush stroke from `from` (the previous dab, `None` at the stroke's start) to
/// `to`, a quarter of the radius apart, so a fast drag still paints a continuous line.
pub fn stroke_dabs(from: Option<[f32; 2]>, to: [f32; 2], brush: &BrushSettings, aspect: f32) -> Vec<Dab> {
    let dab = |at| Dab {
        at,
        radius: brush.size,
        feather: brush.feather,
        flow: brush.flow,
        erase: brush.erase,
    };
    let Some(from) = from else {
        return vec![dab(to)];
    };
    let spacing = (brush.size * 0.25).max(1e-4);
    let steps = (distance(from, to, aspect) / spacing).floor() as usize;
    (1..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            dab([from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t])
        })
        .collect()
}

/// The last point a stroke reached, for the next pointer move: where its last dab went, or
/// `from` when the pointer has not moved far enough for a new dab.
pub fn stroke_end(from: [f32; 2], dabs: &[Dab]) -> [f32; 2] {
    dabs.last().map_or(from, |d| d.at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_params_map_to_their_fields() {
        let mut a = LocalAmounts::default();
        for (i, p) in MaskParam::ALL.into_iter().enumerate() {
            *p.field(&mut a) = i as f32 + 1.0;
            assert_eq!(p.get(&a), i as f32 + 1.0);
            assert!(!p.label().is_empty());
            let (lo, hi) = p.range();
            assert!(lo < 0.0 && hi > 0.0);
        }
        assert_eq!(
            [
                a.exposure,
                a.contrast,
                a.highlights,
                a.shadows,
                a.texture,
                a.clarity,
                a.dehaze
            ],
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]
        );
        assert_eq!([a.temperature, a.tint, a.saturation], [8.0, 9.0, 10.0]);
        assert_eq!(MaskParam::Exposure.decimals(), 2);
    }

    #[test]
    fn new_masks_are_numbered_by_kind_and_limited() {
        let first = new_mask(linear_from_drag([0.0, 0.0], [0.0, 1.0]), &[]);
        assert_eq!(first.name, "Linear Gradient");
        assert_eq!(first.amounts.exposure, 0.5);
        let second = new_mask(
            linear_from_drag([0.0, 0.0], [0.0, 1.0]),
            std::slice::from_ref(&first),
        );
        assert_eq!(second.name, "Linear Gradient 2");
        let full = vec![first; MAX_MASKS];
        assert!(!can_add_mask(&full));
        assert!(can_add_mask(&full[1..]));
    }

    #[test]
    fn radial_drag_measures_in_photo_heights() {
        let MaskShape::Radial { radius, centre, .. } = radial_from_drag([0.5, 0.5], [0.6, 0.7], 1.5) else {
            panic!()
        };
        assert_eq!(centre, [0.5, 0.5]);
        assert!((radius[0] - 0.15).abs() < 1e-6 && (radius[1] - 0.2).abs() < 1e-6);
        let MaskShape::Radial { radius, .. } = radial_from_drag([0.5, 0.5], [0.5, 0.5], 1.5) else {
            panic!()
        };
        assert_eq!(radius, [0.02, 0.02], "a click still makes a visible mask");
    }

    #[test]
    fn handles_are_hit_and_moved() {
        let s = linear_from_drag([0.2, 0.2], [0.8, 0.8]);
        assert_eq!(
            hit_mask_handle(&s, [0.21, 0.2], 1.0, 0.02),
            Some(MaskHandle::LinearStart)
        );
        assert_eq!(
            hit_mask_handle(&s, [0.8, 0.79], 1.0, 0.02),
            Some(MaskHandle::LinearEnd)
        );
        assert_eq!(hit_mask_handle(&s, [0.5, 0.5], 1.0, 0.02), None);
        let MaskShape::Linear { start, end } = move_handle(&s, MaskHandle::LinearEnd, [0.1, -0.1]) else {
            panic!()
        };
        assert_eq!(start, [0.2, 0.2]);
        assert!((end[0] - 0.9).abs() < 1e-6 && (end[1] - 0.7).abs() < 1e-6);
        let r = radial_from_drag([0.5, 0.5], [0.6, 0.6], 1.0);
        assert_eq!(
            hit_mask_handle(&r, [0.5, 0.505], 1.0, 0.02),
            Some(MaskHandle::RadialCentre)
        );
        let MaskShape::Radial { centre, .. } = move_handle(&r, MaskHandle::RadialCentre, [0.1, 0.0]) else {
            panic!()
        };
        assert!((centre[0] - 0.6).abs() < 1e-6);
        assert!(mask_handles(&MaskShape::Brush { dabs: vec![] }).is_empty());
    }

    #[test]
    fn strokes_space_dabs_evenly() {
        let brush = BrushSettings {
            size: 0.04,
            ..BrushSettings::default()
        };
        let first = stroke_dabs(None, [0.5, 0.5], &brush, 1.0);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].radius, 0.04);
        // 0.1 apart with a 0.01 spacing: ten dabs, the last on the pointer.
        let line = stroke_dabs(Some([0.5, 0.5]), [0.6, 0.5], &brush, 1.0);
        assert_eq!(line.len(), 10);
        assert!((line[9].at[0] - 0.6).abs() < 1e-6);
        assert_eq!(stroke_end([0.5, 0.5], &line), line[9].at);
        let short = stroke_dabs(Some([0.5, 0.5]), [0.505, 0.5], &brush, 1.0);
        assert!(short.is_empty());
        assert_eq!(stroke_end([0.5, 0.5], &short), [0.5, 0.5]);
        let erase = BrushSettings { erase: true, ..brush };
        assert!(stroke_dabs(None, [0.1, 0.1], &erase, 1.0)[0].erase);
    }

    #[test]
    fn selection_follows_the_mask_count() {
        let mut t = MaskTool {
            selected: Some(3),
            ..MaskTool::default()
        };
        t.fit(5);
        assert_eq!(t.selected, Some(3));
        t.fit(2);
        assert_eq!(t.selected, Some(1));
        t.fit(0);
        assert_eq!(t.selected, None);
        t.mode = MaskMode::Paint;
        t.photo_changed();
        assert_eq!(t.mode, MaskMode::Edit);
    }
}
