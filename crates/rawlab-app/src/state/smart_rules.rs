//! The smart collection editor: the rules being edited, which field each rule row checks,
//! the words its menus show, and whether the rules can be saved.

use rawlab_core::catalog::{CollectionId, Compare, Matching, Rule, SmartRules, TextMatch};
use rawlab_core::{ColorLabel, Flag};

use super::collections::CollectionAction;

/// What a rule row checks; picking another field starts that field's default rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleField {
    Rating,
    Flag,
    Label,
    Edited,
    Keyword,
    FileName,
    Camera,
    Lens,
    Captured,
}

impl RuleField {
    /// Every field, in menu order.
    pub const ALL: [RuleField; 9] = [
        RuleField::Rating,
        RuleField::Flag,
        RuleField::Label,
        RuleField::Edited,
        RuleField::Keyword,
        RuleField::FileName,
        RuleField::Camera,
        RuleField::Lens,
        RuleField::Captured,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RuleField::Rating => "Rating",
            RuleField::Flag => "Flag",
            RuleField::Label => "Color label",
            RuleField::Edited => "Edits",
            RuleField::Keyword => "Keyword",
            RuleField::FileName => "File name",
            RuleField::Camera => "Camera",
            RuleField::Lens => "Lens",
            RuleField::Captured => "Capture date",
        }
    }

    pub fn of(rule: &Rule) -> RuleField {
        match rule {
            Rule::Rating { .. } => RuleField::Rating,
            Rule::Flag { .. } => RuleField::Flag,
            Rule::Label { .. } => RuleField::Label,
            Rule::Edited { .. } => RuleField::Edited,
            Rule::Keyword { .. } => RuleField::Keyword,
            Rule::FileName { .. } => RuleField::FileName,
            Rule::Camera { .. } => RuleField::Camera,
            Rule::Lens { .. } => RuleField::Lens,
            Rule::Captured { .. } => RuleField::Captured,
        }
    }

    /// The rule a new row of this field starts with.
    pub fn default_rule(self) -> Rule {
        let text = || (TextMatch::Contains, String::new());
        match self {
            RuleField::Rating => Rule::Rating {
                compare: Compare::AtLeast,
                stars: 1,
            },
            RuleField::Flag => Rule::Flag { flag: Flag::Pick },
            RuleField::Label => Rule::Label {
                label: ColorLabel::Red,
            },
            RuleField::Edited => Rule::Edited { edited: true },
            RuleField::Keyword => {
                let (text, value) = text();
                Rule::Keyword { text, value }
            }
            RuleField::FileName => {
                let (text, value) = text();
                Rule::FileName { text, value }
            }
            RuleField::Camera => {
                let (text, value) = text();
                Rule::Camera { text, value }
            }
            RuleField::Lens => {
                let (text, value) = text();
                Rule::Lens { text, value }
            }
            RuleField::Captured => Rule::Captured {
                compare: Compare::AtLeast,
                date: String::new(),
            },
        }
    }
}

/// Menu words for how the rules combine.
pub fn matching_label(m: Matching) -> &'static str {
    match m {
        Matching::All => "all of these rules",
        Matching::Any => "any of these rules",
        Matching::None => "none of these rules",
    }
}

/// Menu words for a comparison, of stars or (`dated`) of a capture day.
pub fn compare_label(c: Compare, dated: bool) -> &'static str {
    match (c, dated) {
        (Compare::AtLeast, false) => "is at least",
        (Compare::AtMost, false) => "is at most",
        (Compare::Exactly, false) => "is",
        (Compare::AtLeast, true) => "is on or after",
        (Compare::AtMost, true) => "is on or before",
        (Compare::Exactly, true) => "is on",
    }
}

pub fn text_match_label(t: TextMatch) -> &'static str {
    match t {
        TextMatch::Contains => "contains",
        TextMatch::DoesNotContain => "does not contain",
        TextMatch::Is => "is",
    }
}

/// A smart collection being made (`editing` is `None`) or having its rules changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartDraft {
    pub editing: Option<CollectionId>,
    pub name: String,
    pub rules: SmartRules,
}

impl SmartDraft {
    /// A new smart collection, starting with one rule (rated at least one star).
    pub fn new() -> Self {
        Self {
            editing: None,
            name: String::new(),
            rules: SmartRules {
                rules: vec![RuleField::Rating.default_rule()],
                ..SmartRules::default()
            },
        }
    }

    /// Change the rules of collection `id`, named `name`.
    pub fn edit(id: CollectionId, name: &str, rules: &SmartRules) -> Self {
        Self {
            editing: Some(id),
            name: name.to_string(),
            rules: rules.clone(),
        }
    }

    /// Make rule `i` check `field` (a new default rule unless it already does).
    pub fn set_field(&mut self, i: usize, field: RuleField) {
        if let Some(rule) = self.rules.rules.get_mut(i)
            && RuleField::of(rule) != field
        {
            *rule = field.default_rule();
        }
    }

    pub fn add_rule(&mut self) {
        self.rules.rules.push(RuleField::Rating.default_rule());
    }

    pub fn remove_rule(&mut self, i: usize) {
        if i < self.rules.rules.len() {
            self.rules.rules.remove(i);
        }
    }

    /// Why the draft cannot be saved yet, if it cannot.
    pub fn problem(&self) -> Option<String> {
        if self.editing.is_none() && self.name.trim().is_empty() {
            return Some("Give the smart collection a name.".into());
        }
        self.rules.rules.iter().find_map(|r| match r {
            Rule::Captured { date, .. } if !is_day(date.trim()) => {
                Some("Write capture dates as year-month-day, like 2024-06-15.".into())
            }
            Rule::Keyword { value, .. }
            | Rule::FileName { value, .. }
            | Rule::Camera { value, .. }
            | Rule::Lens { value, .. }
                if value.trim().is_empty() =>
            {
                Some("Fill in the text each rule looks for.".into())
            }
            _ => None,
        })
    }

    /// What saving asks the catalog to do (check [`Self::problem`] first).
    pub fn action(&self) -> CollectionAction {
        match self.editing {
            None => CollectionAction::CreateSmart {
                name: self.name.clone(),
                rules: self.rules.clone(),
            },
            Some(id) => CollectionAction::SetRules(id, self.rules.clone()),
        }
    }
}

impl Default for SmartDraft {
    fn default() -> Self {
        Self::new()
    }
}

/// `YYYY-MM-DD` with a month 01-12 and a day 01-31.
fn is_day(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !digits(0..4) || !digits(5..7) || !digits(8..10) {
        return false;
    }
    let month: u8 = s[5..7].parse().unwrap_or(0);
    let day: u8 = s[8..10].parse().unwrap_or(0);
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_round_trips_through_its_default_rule() {
        for f in RuleField::ALL {
            assert_eq!(RuleField::of(&f.default_rule()), f, "{}", f.label());
        }
    }

    #[test]
    fn rows_change_field_and_come_and_go() {
        let mut d = SmartDraft::new();
        d.rules.rules[0] = Rule::Rating {
            compare: Compare::AtLeast,
            stars: 4,
        };
        d.set_field(0, RuleField::Rating);
        assert_eq!(
            d.rules.rules[0],
            Rule::Rating {
                compare: Compare::AtLeast,
                stars: 4
            },
            "same field keeps its values"
        );
        d.set_field(0, RuleField::Flag);
        assert_eq!(d.rules.rules[0], Rule::Flag { flag: Flag::Pick });
        d.add_rule();
        d.remove_rule(0);
        d.remove_rule(9);
        assert_eq!(d.rules.rules, [RuleField::Rating.default_rule()]);
    }

    #[test]
    fn a_draft_needs_a_name_and_real_dates() {
        let mut d = SmartDraft::new();
        assert!(d.problem().unwrap().contains("name"));
        d.name = "Best".into();
        assert_eq!(d.problem(), None);
        d.rules.rules.push(Rule::Captured {
            compare: Compare::Exactly,
            date: "2024-13-01".into(),
        });
        assert!(d.problem().unwrap().contains("2024-06-15"));
        d.rules.rules[1] = Rule::Captured {
            compare: Compare::Exactly,
            date: " 2024-06-15 ".into(),
        };
        assert_eq!(d.problem(), None);
        d.rules.rules.push(RuleField::Camera.default_rule());
        assert!(
            d.problem().unwrap().contains("text"),
            "an empty text matches everything"
        );
        d.rules.rules.pop();
        assert!(matches!(d.action(), CollectionAction::CreateSmart { name, .. } if name == "Best"));
        let id = CollectionId(2);
        let e = SmartDraft::edit(id, "Best", &d.rules);
        assert_eq!(e.action(), CollectionAction::SetRules(id, d.rules.clone()));
    }
}
