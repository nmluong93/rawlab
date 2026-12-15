//! A photo's edit history: every recipe it went through, each with a label, and the step the
//! photo is at now. Undo and redo move along it; jumping to an older step and editing drops
//! the steps after it, as in Lightroom's History panel. The catalog keeps it per photo.

use serde::{Deserialize, Serialize};

use crate::recipe::{EditRecipe, ProcessVersion, RecipeError};

/// The most steps kept; older ones are dropped first.
pub const MAX_HISTORY: usize = 200;

/// One step: what changed, and the recipe after it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryStep {
    pub label: String,
    pub recipe: EditRecipe,
}

/// The steps and where the photo is among them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditHistory {
    steps: Vec<HistoryStep>,
    current: usize,
}

impl EditHistory {
    /// A history whose only step is `recipe` (the photo as opened).
    pub fn new(label: &str, recipe: EditRecipe) -> Self {
        Self {
            steps: vec![HistoryStep {
                label: label.to_string(),
                recipe,
            }],
            current: 0,
        }
    }

    pub fn steps(&self) -> &[HistoryStep] {
        &self.steps
    }

    /// Index of the step the photo is at.
    pub fn current(&self) -> usize {
        self.current
    }

    pub fn recipe(&self) -> &EditRecipe {
        &self.steps[self.current].recipe
    }

    /// Record a change. A new step drops any steps after the current one; with `new_step`
    /// false (the rest of a slider drag) the current step is updated instead, unless it is the
    /// first step, which always stays as the photo was opened.
    pub fn record(&mut self, label: String, recipe: EditRecipe, new_step: bool) {
        if !new_step && self.current > 0 {
            self.steps[self.current] = HistoryStep { label, recipe };
            self.steps.truncate(self.current + 1);
            return;
        }
        self.steps.truncate(self.current + 1);
        self.steps.push(HistoryStep { label, recipe });
        if self.steps.len() > MAX_HISTORY {
            let extra = self.steps.len() - MAX_HISTORY;
            self.steps.drain(..extra);
        }
        self.current = self.steps.len() - 1;
    }

    /// The step before the current one, if any.
    pub fn previous(&self) -> Option<&HistoryStep> {
        self.current.checked_sub(1).map(|i| &self.steps[i])
    }

    pub fn can_undo(&self) -> bool {
        self.current > 0
    }

    pub fn can_redo(&self) -> bool {
        self.current + 1 < self.steps.len()
    }

    /// Move one step back; returns whether it moved.
    pub fn undo(&mut self) -> bool {
        self.jump(self.current.wrapping_sub(1))
    }

    /// Move one step forward; returns whether it moved.
    pub fn redo(&mut self) -> bool {
        self.jump(self.current + 1)
    }

    /// Go to step `i` (a click in the History panel); returns whether it moved.
    pub fn jump(&mut self, i: usize) -> bool {
        if i >= self.steps.len() || i == self.current {
            return false;
        }
        self.current = i;
        true
    }

    /// Serialize for the catalog.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a history always serializes")
    }

    /// Read a stored history. One with a recipe from a newer build, or one that is broken, is
    /// refused, so it is never shown with the wrong math.
    pub fn from_json(json: &str) -> Result<Self, RecipeError> {
        let h: EditHistory = serde_json::from_str(json).map_err(RecipeError::Json)?;
        if h.steps.is_empty() || h.current >= h.steps.len() {
            return Err(RecipeError::Json(serde::de::Error::custom(
                "history has no current step",
            )));
        }
        for step in &h.steps {
            if ProcessVersion::from_number(step.recipe.process_version).is_none() {
                return Err(RecipeError::UnsupportedVersion(step.recipe.process_version));
            }
        }
        Ok(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exposure(ev: f32) -> EditRecipe {
        EditRecipe {
            exposure: ev,
            ..EditRecipe::default()
        }
    }

    #[test]
    fn steps_undo_redo_and_jump() {
        let mut h = EditHistory::new("Opened", EditRecipe::default());
        assert!(!h.can_undo() && !h.can_redo());
        h.record("Exposure".into(), exposure(1.0), true);
        h.record("Exposure".into(), exposure(2.0), true);
        assert_eq!(h.steps().len(), 3);
        assert!(h.undo());
        assert_eq!(h.recipe().exposure, 1.0);
        assert!(h.redo());
        assert_eq!(h.recipe().exposure, 2.0);
        assert!(!h.redo());
        assert!(h.jump(0));
        assert_eq!(*h.recipe(), EditRecipe::default());
        assert!(!h.undo());
        assert!(!h.jump(9));
    }

    #[test]
    fn a_drag_updates_its_step() {
        let mut h = EditHistory::new("Opened", EditRecipe::default());
        h.record("Exposure +0.10".into(), exposure(0.1), true);
        h.record("Exposure +0.50".into(), exposure(0.5), false);
        assert_eq!(h.steps().len(), 2);
        assert_eq!(h.steps()[1].label, "Exposure +0.50");
        assert_eq!(h.previous().unwrap().label, "Opened");
    }

    #[test]
    fn the_opened_step_is_never_overwritten() {
        let mut h = EditHistory::new("Opened", EditRecipe::default());
        h.record("Exposure".into(), exposure(1.0), false);
        assert_eq!(h.steps().len(), 2);
        assert_eq!(h.steps()[0].recipe, EditRecipe::default());
    }

    #[test]
    fn editing_after_a_jump_drops_later_steps() {
        let mut h = EditHistory::new("Opened", EditRecipe::default());
        h.record("a".into(), exposure(1.0), true);
        h.record("b".into(), exposure(2.0), true);
        h.jump(1);
        h.record("c".into(), exposure(-1.0), true);
        let labels: Vec<&str> = h.steps().iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["Opened", "a", "c"]);
        assert_eq!(h.current(), 2);
    }

    #[test]
    fn oldest_steps_go_first_past_the_limit() {
        let mut h = EditHistory::new("Opened", EditRecipe::default());
        for i in 0..MAX_HISTORY + 5 {
            h.record(format!("{i}"), exposure(i as f32 / 100.0), true);
        }
        assert_eq!(h.steps().len(), MAX_HISTORY);
        assert_eq!(h.current(), MAX_HISTORY - 1);
        assert_eq!(h.steps()[0].label, "5");
    }

    #[test]
    fn json_round_trip_and_refusals() {
        let mut h = EditHistory::new("Opened", EditRecipe::default());
        h.record("Exposure".into(), exposure(1.0), true);
        h.undo();
        let back = EditHistory::from_json(&h.to_json()).unwrap();
        assert_eq!(back, h);

        let mut future = h.clone();
        future.steps[1].recipe.process_version = 99;
        assert!(matches!(
            EditHistory::from_json(&future.to_json()),
            Err(RecipeError::UnsupportedVersion(99))
        ));
        assert!(EditHistory::from_json(r#"{"steps":[],"current":0}"#).is_err());
        assert!(EditHistory::from_json("nope").is_err());
    }
}
