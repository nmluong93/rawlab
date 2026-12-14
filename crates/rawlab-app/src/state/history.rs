//! History panel logic: naming each step from what changed, resuming a stored history, and
//! default snapshot names.

use rawlab_core::{EditHistory, EditRecipe};

use super::slider::Slider;

/// The first step of a photo's history.
pub const OPENED: &str = "Opened";

/// A History label for the change from `before` to `after`: the slider and its new value
/// when one slider moved, otherwise the part of the recipe that changed.
pub fn describe_change(before: &EditRecipe, after: &EditRecipe) -> String {
    if before.white_balance != after.white_balance {
        return "White Balance".into();
    }
    let moved: Vec<(Slider, f32)> = Slider::every()
        .into_iter()
        .filter_map(|s| {
            let (a, b) = (s.field(before)?, s.field(after)?);
            (a != b).then_some((s, *b))
        })
        .collect();
    match moved.as_slice() {
        [] => {}
        [(s, v)] => return format!("{} {}", s.history_label(), signed(*v, s.decimals())),
        [(s, _), rest @ ..] => {
            return format!("{} and {} more", s.history_label(), rest.len());
        }
    }
    if before.crop != after.crop {
        "Crop & Straighten".into()
    } else if before.tone_curve != after.tone_curve {
        "Point Curve".into()
    } else if before.lens != after.lens {
        "Lens Corrections".into()
    } else if before.hsl != after.hsl {
        "Color Mixer".into()
    } else {
        "Edit".into()
    }
}

fn signed(v: f32, decimals: usize) -> String {
    let text = format!("{v:+.decimals$}");
    // "-0" and "+0" read as plain 0.
    if text
        .trim_start_matches(['+', '-'])
        .chars()
        .all(|c| c == '0' || c == '.')
    {
        format!("{:.decimals$}", 0.0)
    } else {
        text
    }
}

/// The history to edit a photo with: the stored one when it ends where the saved recipe is
/// (`current` matches), otherwise a new one that starts at the saved recipe. A stored history
/// that does not match was left behind by edits made elsewhere (Sync, a newer save).
pub fn resume_history(saved: &EditRecipe, stored: Option<EditHistory>) -> EditHistory {
    match stored {
        Some(h) if h.recipe() == saved => h,
        _ => EditHistory::new(OPENED, saved.clone()),
    }
}

/// A snapshot name for when the user typed none: `Snapshot N`.
pub fn snapshot_name(typed: &str, existing: usize) -> String {
    match typed.trim() {
        "" => format!("Snapshot {}", existing + 1),
        name => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use rawlab_core::{Crop, HslBand, WhiteBalance};

    use super::*;

    #[test]
    fn one_slider_is_named_with_its_value() {
        let a = EditRecipe::default();
        let b = EditRecipe {
            exposure: 0.5,
            ..a.clone()
        };
        assert_eq!(describe_change(&a, &b), "Exposure +0.50");
        let c = EditRecipe {
            shadows: -30.0,
            ..a.clone()
        };
        assert_eq!(describe_change(&a, &c), "Shadows -30");
        assert_eq!(describe_change(&c, &a), "Shadows 0");
    }

    #[test]
    fn ambiguous_sliders_say_where_they_are() {
        let a = EditRecipe::default();
        let mut b = a.clone();
        b.hsl[0] = HslBand {
            saturation: 20.0,
            ..b.hsl[0]
        };
        assert_eq!(describe_change(&a, &b), "Saturation Red +20");
        let mut c = a.clone();
        c.tone_curve.highlights = 10.0;
        assert_eq!(describe_change(&a, &c), "Curve Highlights +10");
        let mut d = a.clone();
        d.sharpening.amount = 40.0;
        assert_eq!(describe_change(&a, &d), "Sharpening Amount +40");
    }

    #[test]
    fn several_changes_and_other_parts() {
        let a = EditRecipe::default();
        let b = EditRecipe {
            exposure: 1.0,
            contrast: 10.0,
            clarity: 5.0,
            ..a.clone()
        };
        assert_eq!(describe_change(&a, &b), "Exposure and 2 more");
        let c = EditRecipe {
            white_balance: WhiteBalance::Custom {
                temperature: 5000.0,
                tint: 0.0,
            },
            ..a.clone()
        };
        assert_eq!(describe_change(&a, &c), "White Balance");
        let d = EditRecipe {
            crop: Crop {
                angle: 2.0,
                ..Crop::default()
            },
            ..a.clone()
        };
        assert_eq!(describe_change(&a, &d), "Crop & Straighten");
        assert_eq!(describe_change(&a, &a), "Edit");
    }

    #[test]
    fn every_slider_has_a_history_label() {
        for s in Slider::every() {
            assert!(!s.history_label().is_empty(), "{s:?}");
        }
    }

    #[test]
    fn stored_history_is_resumed_only_when_it_matches() {
        let saved = EditRecipe {
            exposure: 1.0,
            ..EditRecipe::default()
        };
        let mut h = EditHistory::new(OPENED, EditRecipe::default());
        h.record("Exposure +1.00".into(), saved.clone(), true);
        assert_eq!(resume_history(&saved, Some(h.clone())).steps().len(), 2);
        let other = EditRecipe::default();
        let fresh = resume_history(&other, Some(h));
        assert_eq!(fresh.steps().len(), 1);
        assert_eq!(fresh.steps()[0].label, OPENED);
        assert_eq!(resume_history(&saved, None).recipe(), &saved);
    }

    #[test]
    fn snapshot_names_default_to_a_number() {
        assert_eq!(snapshot_name("  ", 2), "Snapshot 3");
        assert_eq!(snapshot_name(" Warm ", 2), "Warm");
    }
}
