//! Auto: what a request sets, running it (pure, for a background job), and which sliders it
//! covers. Applying the result goes through [`EditorState::apply_auto`].

use rawlab_core::{
    AnalysisProxy, AutoSettings, EditRecipe, RawFrame, WhiteBalance, auto_settings, auto_white_balance,
};

use super::editor::EditorState;
use super::slider::Slider;

/// What an Auto request sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoTarget {
    /// The Auto button: every slider in [`Slider::AUTO`].
    Tone,
    /// Auto white balance: temperature and tint.
    WhiteBalance,
    /// Shift+double-click on one slider's label: just that slider.
    Slider(Slider),
}

/// The values an Auto request chose. White balance is `None` when the photo gave no estimate;
/// the recipe then stays as it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AutoResult {
    Tone(AutoSettings),
    WhiteBalance(Option<WhiteBalance>),
}

impl AutoTarget {
    /// The request for Shift+double-click on `s`, if Auto has a value for it.
    pub fn for_slider(s: Slider) -> Option<Self> {
        (Slider::AUTO.contains(&s) || matches!(s, Slider::Temperature | Slider::Tint))
            .then_some(AutoTarget::Slider(s))
    }

    /// What a double-click on `s` asks for: its Auto value with Shift held (if Auto has one),
    /// otherwise `None`, which means reset the slider.
    pub fn on_double_click(s: Slider, shift: bool) -> Option<Self> {
        Self::for_slider(s).filter(|_| shift)
    }

    /// The History panel's name for this request's step.
    pub fn history_label(self) -> String {
        match self {
            AutoTarget::Tone => "Auto Tone".to_string(),
            AutoTarget::WhiteBalance => "Auto White Balance".to_string(),
            AutoTarget::Slider(s) => format!("Auto {}", s.label()),
        }
    }

    fn wants_white_balance(self) -> bool {
        matches!(
            self,
            AutoTarget::WhiteBalance | AutoTarget::Slider(Slider::Temperature | Slider::Tint)
        )
    }
}

/// Work out the values for `target`. Pure and quick (tens of ms), run on a worker thread.
pub fn run_auto(
    target: AutoTarget,
    proxy: &AnalysisProxy,
    frame: &RawFrame,
    recipe: &EditRecipe,
) -> AutoResult {
    if target.wants_white_balance() {
        AutoResult::WhiteBalance(auto_white_balance(proxy, frame))
    } else {
        AutoResult::Tone(auto_settings(proxy, frame, recipe))
    }
}

impl EditorState {
    /// Apply an Auto result as one undo step. `started_at` is the revision the request was made
    /// at: if the recipe changed since (the user moved a slider while Auto ran), the result is
    /// stale and dropped. Returns whether it was applied.
    pub fn apply_auto(&mut self, started_at: u64, target: AutoTarget, result: AutoResult) -> bool {
        if started_at != self.revision() {
            return false;
        }
        let mut next = self.recipe().clone();
        match (target, result) {
            (AutoTarget::Tone, AutoResult::Tone(a)) => a.write(&mut next),
            (AutoTarget::WhiteBalance, AutoResult::WhiteBalance(Some(wb))) => next.white_balance = wb,
            (AutoTarget::Slider(s), AutoResult::WhiteBalance(Some(wb))) => {
                let (temp, tint) = match wb {
                    WhiteBalance::Custom { temperature, tint } => (temperature, tint),
                    WhiteBalance::AsShot => self.as_shot(),
                };
                let v = if s == Slider::Tint { tint } else { temp };
                next = self.with_value(s, v);
            }
            (AutoTarget::Slider(s), AutoResult::Tone(a)) => {
                let mut scratch = next.clone();
                a.write(&mut scratch);
                let Some(&v) = s.field(&scratch) else { return false };
                next = self.with_value(s, v);
            }
            _ => return false,
        }
        self.replace(next, &target.history_label())
    }
}
