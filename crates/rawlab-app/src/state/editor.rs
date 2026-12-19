//! The photo's recipe and its edit history. Every change goes through [`EditorState::apply`],
//! which records a labelled History step (memento: whole recipe snapshots) and bumps the
//! revision.

use rawlab_core::recipe::{CURRENT_PROCESS_VERSION, ProcessVersion, Profile};
use rawlab_core::{
    Crop, CurvePoint, EditHistory, EditRecipe, LensCorrection, ProfileLens, ToneCurve, WhiteBalance,
};

use rawlab_core::recipe::{Mask, MaskRefine};

use super::history::{OPENED, describe_change, resume_history};
use super::mask_edit::MaskParam;
use super::slider::{CurveChannel, Slider};

/// The photo being edited: its edit history (whose current step is the recipe) and the
/// as-shot white balance.
#[derive(Debug, Clone)]
pub struct EditorState {
    history: EditHistory,
    /// As-shot white balance as temperature and tint, shown when the recipe uses As Shot.
    as_shot: (f32, f32),
    /// Bumped on every change, so the view knows when to re-render.
    revision: u64,
}

impl EditorState {
    pub fn new(as_shot_temp: f32, as_shot_tint: f32) -> Self {
        Self {
            history: EditHistory::new(OPENED, EditRecipe::default()),
            as_shot: (as_shot_temp, as_shot_tint),
            revision: 0,
        }
    }

    /// Reopen a photo with the edits saved in the catalog, and its stored history when that
    /// ends at those edits. Values outside today's slider ranges are clamped.
    pub fn from_saved(
        as_shot_temp: f32,
        as_shot_tint: f32,
        recipe: &EditRecipe,
        stored: Option<EditHistory>,
    ) -> Self {
        Self {
            history: resume_history(&recipe.clamped(), stored),
            ..Self::new(as_shot_temp, as_shot_tint)
        }
    }

    /// A state that starts from `recipe` with no undo history (tests replaying UI gestures).
    #[cfg(test)]
    pub fn with_recipe_for_test(mut self, recipe: EditRecipe) -> Self {
        self.history = EditHistory::new(OPENED, recipe);
        self
    }

    pub fn recipe(&self) -> &EditRecipe {
        self.history.recipe()
    }

    /// The History panel's steps and the current one; stored in the catalog with the recipe.
    pub fn history(&self) -> &EditHistory {
        &self.history
    }

    /// Go to a History step (a click in the panel).
    pub fn jump(&mut self, step: usize) {
        if self.history.jump(step) {
            self.revision += 1;
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn value(&self, s: Slider) -> f32 {
        let r = self.recipe();
        let (temp, tint) = match r.white_balance {
            WhiteBalance::AsShot => self.as_shot,
            WhiteBalance::Custom { temperature, tint } => (temperature, tint),
        };
        match s {
            Slider::Temperature => temp,
            Slider::Tint => tint,
            _ => *s.field(r).expect("only white balance has no single field"),
        }
    }

    /// As-shot white balance as temperature and tint.
    pub(super) fn as_shot(&self) -> (f32, f32) {
        self.as_shot
    }

    /// Replace the whole recipe as one History step named `label` (Auto). Returns whether
    /// anything changed.
    pub(super) fn replace(&mut self, next: EditRecipe, label: &str) -> bool {
        let rev = self.revision;
        self.apply_recipe(next, label);
        rev != self.revision
    }

    pub fn is_as_shot(&self) -> bool {
        self.recipe().white_balance == WhiteBalance::AsShot
    }

    /// Recipe with one slider changed, clamped to its range. Pure, so callers can preview it.
    pub fn with_value(&self, s: Slider, v: f32) -> EditRecipe {
        let (lo, hi) = s.range();
        let v = v.clamp(lo, hi);
        let mut r = self.recipe().clone();
        let wb = |temp: f32, tint: f32| WhiteBalance::Custom {
            temperature: temp,
            tint,
        };
        match s {
            Slider::Temperature => r.white_balance = wb(v, self.value(Slider::Tint)),
            Slider::Tint => r.white_balance = wb(self.value(Slider::Temperature), v),
            _ => {
                *s.field_mut(&mut r)
                    .expect("only white balance has no single field") = v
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
                let mut next = self.recipe().clone();
                next.white_balance = WhiteBalance::AsShot;
                next
            }
            _ => self.with_value(s, s.default_value()),
        };
        self.apply(next, true);
    }

    /// Replace the whole recipe (paste, preset, snapshot) as one History step named `label`.
    pub fn apply_recipe(&mut self, next: EditRecipe, label: &str) {
        if next != *self.recipe() {
            self.history.record(label.to_string(), next, true);
            self.revision += 1;
        }
    }

    /// Move a slider by `steps` of its fine step (arrow keys over a slider; Shift gives 10).
    pub fn nudge(&mut self, s: Slider, steps: f32) {
        self.set(s, self.value(s) + steps * s.step(), true);
    }

    /// Reset a group of sliders (a panel's Reset) as one undo step.
    pub fn reset_group(&mut self, sliders: &[Slider]) {
        let mut next = self.recipe().clone();
        for &s in sliders {
            match s {
                Slider::Temperature | Slider::Tint => next.white_balance = WhiteBalance::AsShot,
                _ => {
                    *s.field_mut(&mut next)
                        .expect("only white balance has no single field") = s.default_value()
                }
            }
        }
        self.apply(next, true);
    }

    pub fn curve_points(&self, ch: CurveChannel) -> &[CurvePoint] {
        ch.points(&self.recipe().tone_curve)
    }

    /// Replace one point curve. `begin_edit` as in [`EditorState::set`].
    pub fn set_curve_points(&mut self, ch: CurveChannel, points: Vec<CurvePoint>, begin_edit: bool) {
        let mut next = self.recipe().clone();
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
        let mut next = self.recipe().clone();
        next.hsl = EditRecipe::default().hsl;
        self.apply(next, true);
    }

    /// Reset every Color Grading wheel, Blending and Balance.
    pub fn reset_color_grading(&mut self) {
        let mut next = self.recipe().clone();
        next.color_grading = EditRecipe::default().color_grading;
        self.apply(next, true);
    }

    /// Reset the Calibration panel.
    pub fn reset_calibration(&mut self) {
        let mut next = self.recipe().clone();
        next.calibration = EditRecipe::default().calibration;
        self.apply(next, true);
    }

    /// Reset the Effects panel.
    pub fn reset_effects(&mut self) {
        let mut next = self.recipe().clone();
        next.effects = EditRecipe::default().effects;
        self.apply(next, true);
    }

    /// Enable Profile Corrections on or off.
    pub fn set_lens_profile(&mut self, on: bool) {
        let mut next = self.recipe().clone();
        next.lens.profile = on;
        self.apply(next, true);
    }

    /// Remove Chromatic Aberration on or off.
    pub fn set_remove_ca(&mut self, on: bool) {
        let mut next = self.recipe().clone();
        next.lens.remove_ca = on;
        self.apply(next, true);
    }

    /// Pick a lens profile by hand (`None` goes back to the automatic one). Picking a profile
    /// also turns profile corrections on, as choosing a lens in Lightroom does.
    pub fn set_profile_lens(&mut self, lens: Option<ProfileLens>) {
        let mut next = self.recipe().clone();
        next.lens.profile |= lens.is_some();
        next.lens.profile_lens = lens;
        self.apply(next, true);
    }

    /// Reset the whole Lens Corrections panel.
    pub fn reset_lens(&mut self) {
        let mut next = self.recipe().clone();
        next.lens = LensCorrection::default();
        self.apply(next, true);
    }

    /// Reset the Detail panel (sharpening and noise reduction).
    pub fn reset_detail(&mut self) {
        let mut next = self.recipe().clone();
        let d = EditRecipe::default();
        next.sharpening = d.sharpening;
        next.noise_reduction = d.noise_reduction;
        self.apply(next, true);
    }

    /// Replace the crop and straighten angle. `begin_edit` as in [`EditorState::set`].
    pub fn set_crop(&mut self, crop: Crop, begin_edit: bool) {
        let mut next = self.recipe().clone();
        next.crop = crop.clamped();
        self.apply(next, begin_edit);
    }

    /// Pick the camera color profile, as one History step.
    pub fn set_profile(&mut self, profile: Profile) {
        let label = format!("Profile: {}", profile.label());
        let mut next = self.recipe().clone();
        next.profile = profile;
        self.apply_recipe(next, &label);
    }

    /// Set the white balance (a preset or the eyedropper) as one History step named `label`.
    pub fn set_white_balance(&mut self, wb: WhiteBalance, label: &str) {
        let mut next = self.recipe().clone();
        next.white_balance = wb;
        self.apply_recipe(next, label);
    }

    /// Replace the masks. `begin_edit` as in [`EditorState::set`]: one drag of a handle or
    /// one brush stroke is one History step.
    pub fn set_masks(&mut self, masks: Vec<Mask>, begin_edit: bool) {
        let mut next = self.recipe().clone();
        next.masks = masks;
        self.apply(next, begin_edit);
    }

    /// Replace the spot removal spots. `begin_edit` as in [`EditorState::set`]: one drag of
    /// a spot or its source is one History step.
    pub fn set_spots(&mut self, spots: Vec<rawlab_core::recipe::Spot>, begin_edit: bool) {
        let mut next = self.recipe().clone();
        next.spots = spots;
        self.apply(next, begin_edit);
    }

    /// Set one setting of mask `i` (its slider), clamped to the slider's range.
    pub fn set_mask_amount(&mut self, i: usize, param: MaskParam, v: f32, begin_edit: bool) {
        let mut masks = self.recipe().masks.clone();
        let Some(m) = masks.get_mut(i) else { return };
        let (lo, hi) = param.range();
        *param.field(&mut m.amounts) = v.clamp(lo, hi);
        self.set_masks(masks, begin_edit);
    }

    /// Set mask `i`'s Amount and range. Clamped; a missing mask changes nothing.
    pub fn set_mask_refine(&mut self, i: usize, refine: MaskRefine, begin_edit: bool) {
        let mut masks = self.recipe().masks.clone();
        let Some(m) = masks.get_mut(i) else { return };
        m.refine = refine.clamped();
        self.set_masks(masks, begin_edit);
    }

    pub fn set_as_shot(&mut self) {
        let mut next = self.recipe().clone();
        next.white_balance = WhiteBalance::AsShot;
        self.apply(next, true);
    }

    /// The recipe was made with an older process version than new edits get.
    pub fn has_old_process(&self) -> bool {
        self.recipe().process() != ProcessVersion::CURRENT
    }

    /// What updating an old recipe changes, for the Develop panel's notice.
    pub fn process_update_note(&self) -> String {
        let v = self.recipe().process_version;
        let changes = match self.recipe().process() {
            ProcessVersion::V1 => {
                "weaker Blacks and Whites, no highlight recovery, softer demosaic, global Highlights and Shadows, \
                 single-scale noise reduction"
            }
            ProcessVersion::V2 => {
                "no highlight recovery, softer demosaic, global Highlights and Shadows, single-scale noise reduction"
            }
            ProcessVersion::V3 => {
                "softer demosaic with more color fringes at 1:1, global Highlights and Shadows, \
                 single-scale noise reduction"
            }
            ProcessVersion::V4 => {
                "global Highlights and Shadows, which flatten bright midtones and textures, \
                 single-scale noise reduction"
            }
            ProcessVersion::V5 => "single-scale noise reduction, which leaves color blotches at high ISO",
            ProcessVersion::V6 => return String::new(),
        };
        format!("This photo uses process version {v}: {changes}.")
    }

    /// Move the recipe to the current process version, keeping every slider value. The look
    /// can change (that is the point), so it is one undoable History step.
    pub fn update_process_version(&mut self) {
        let mut next = self.recipe().clone();
        next.process_version = CURRENT_PROCESS_VERSION;
        self.apply_recipe(next, "Update Process Version");
    }

    pub fn reset_all(&mut self) {
        self.apply(EditRecipe::default(), true);
    }

    fn apply(&mut self, next: EditRecipe, begin_edit: bool) {
        if next == *self.recipe() {
            return;
        }
        // A drag's later changes update its step, so its label compares with the step before.
        let before = match self.history.previous() {
            Some(prev) if !begin_edit => &prev.recipe,
            _ => self.recipe(),
        };
        let label = describe_change(before, &next);
        self.history.record(label, next, begin_edit);
        self.revision += 1;
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) {
        if self.history.undo() {
            self.revision += 1;
        }
    }

    pub fn redo(&mut self) {
        if self.history.redo() {
            self.revision += 1;
        }
    }
}
