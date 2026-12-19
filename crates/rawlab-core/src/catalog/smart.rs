//! Smart collections: rules that pick photos by their marks, keywords, file facts and
//! capture date, so the collection fills itself. Rules are stored as versioned JSON; rules
//! from a newer build are kept as they are and never overwritten.

use serde::{Deserialize, Serialize};

use super::keywords::keyword_key;
use super::marks::{ColorLabel, Flag};
use super::photo::CatalogPhoto;

/// The rules format this build writes.
pub const SMART_RULES_VERSION: u32 = 1;

/// How the rules combine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matching {
    /// Every rule holds (AND).
    #[default]
    All,
    /// At least one rule holds (OR).
    Any,
    /// No rule holds (NOT any).
    None,
}

/// How a number or date compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compare {
    #[default]
    AtLeast,
    AtMost,
    Exactly,
}

/// How a text compares (ignoring case).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextMatch {
    #[default]
    Contains,
    DoesNotContain,
    Is,
}

/// One condition on a photo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "field", rename_all = "snake_case")]
pub enum Rule {
    Rating {
        compare: Compare,
        stars: u8,
    },
    Flag {
        flag: Flag,
    },
    Label {
        label: ColorLabel,
    },
    Edited {
        edited: bool,
    },
    /// Any keyword contains / is the text; `DoesNotContain`: no keyword contains it.
    Keyword {
        text: TextMatch,
        value: String,
    },
    FileName {
        text: TextMatch,
        value: String,
    },
    Camera {
        text: TextMatch,
        value: String,
    },
    Lens {
        text: TextMatch,
        value: String,
    },
    /// Capture day, `YYYY-MM-DD`: on or after (`AtLeast`), on or before, or on that day.
    /// Photos without a capture time never match.
    Captured {
        compare: Compare,
        date: String,
    },
}

/// A smart collection's rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartRules {
    pub version: u32,
    pub matching: Matching,
    pub rules: Vec<Rule>,
}

impl Default for SmartRules {
    fn default() -> Self {
        Self {
            version: SMART_RULES_VERSION,
            matching: Matching::All,
            rules: Vec::new(),
        }
    }
}

impl SmartRules {
    /// Whether the photo belongs. With no rules, All and None take every photo and Any none.
    pub fn matches(&self, photo: &CatalogPhoto) -> bool {
        let mut each = self.rules.iter().map(|r| r.matches(photo));
        match self.matching {
            Matching::All => each.all(|m| m),
            Matching::Any => each.any(|m| m),
            Matching::None => !each.any(|m| m),
        }
    }

    pub(super) fn to_json(&self) -> String {
        let current = SmartRules {
            version: SMART_RULES_VERSION,
            ..self.clone()
        };
        serde_json::to_string(&current).expect("rules always serialize")
    }

    /// Rules read back, or `None` when they come from a newer build or cannot be read.
    pub(super) fn from_json(text: &str) -> Option<SmartRules> {
        let version = serde_json::from_str::<serde_json::Value>(text)
            .ok()?
            .get("version")?
            .as_u64()?;
        if version > u64::from(SMART_RULES_VERSION) {
            return None;
        }
        serde_json::from_str(text).ok()
    }
}

impl Rule {
    pub fn matches(&self, p: &CatalogPhoto) -> bool {
        match self {
            Rule::Rating { compare, stars } => compare.holds(p.rating.cmp(stars)),
            Rule::Flag { flag } => p.flag == *flag,
            Rule::Label { label } => p.label == *label,
            Rule::Edited { edited } => p.edited == *edited,
            Rule::Keyword { text, value } => {
                let value = keyword_key(value.trim());
                let mut words = p.keywords.iter().map(|k| keyword_key(k));
                match text {
                    TextMatch::Contains => words.any(|k| k.contains(&value)),
                    TextMatch::DoesNotContain => !words.any(|k| k.contains(&value)),
                    TextMatch::Is => words.any(|k| k == value),
                }
            }
            Rule::FileName { text, value } => text.holds(&p.file_name, value),
            Rule::Camera { text, value } => text.holds(p.camera.as_deref().unwrap_or(""), value),
            Rule::Lens { text, value } => text.holds(p.lens.as_deref().unwrap_or(""), value),
            Rule::Captured { compare, date } => p
                .captured
                .as_deref()
                .and_then(capture_day)
                .is_some_and(|day| compare.holds(day.as_str().cmp(date.trim()))),
        }
    }
}

impl Compare {
    fn holds(self, order: std::cmp::Ordering) -> bool {
        use std::cmp::Ordering::*;
        match self {
            Compare::AtLeast => order != Less,
            Compare::AtMost => order != Greater,
            Compare::Exactly => order == Equal,
        }
    }
}

impl TextMatch {
    fn holds(self, have: &str, want: &str) -> bool {
        let (have, want) = (keyword_key(have), keyword_key(want.trim()));
        match self {
            TextMatch::Contains => have.contains(&want),
            TextMatch::DoesNotContain => !have.contains(&want),
            TextMatch::Is => have == want,
        }
    }
}

/// `YYYY:MM:DD HH:MM:SS` (as cameras write it) to `YYYY-MM-DD`.
fn capture_day(captured: &str) -> Option<String> {
    let day = captured.get(..10)?;
    let day = day.replace(':', "-");
    let ok = day.len() == 10
        && day.char_indices().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    ok.then_some(day)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::catalog::PhotoId;

    fn photo() -> CatalogPhoto {
        CatalogPhoto {
            id: PhotoId(1),
            path: PathBuf::from("/p/DSC01234.ARW"),
            file_name: "DSC01234.ARW".into(),
            camera: Some("Sony ILCE-7M2".into()),
            lens: None,
            captured: Some("2024:06:15 18:30:00".into()),
            edited: true,
            has_thumbnail: false,
            rating: 3,
            flag: Flag::Pick,
            label: ColorLabel::Red,
            keywords: vec!["Beach".into(), "Élan".into()],
            collections: Vec::new(),
        }
    }

    fn text(value: &str) -> String {
        value.to_string()
    }

    #[test]
    fn each_rule_checks_its_field() {
        let p = photo();
        let holds = |r: Rule| r.matches(&p);
        assert!(holds(Rule::Rating {
            compare: Compare::AtLeast,
            stars: 3
        }));
        assert!(!holds(Rule::Rating {
            compare: Compare::AtLeast,
            stars: 4
        }));
        assert!(holds(Rule::Rating {
            compare: Compare::AtMost,
            stars: 3
        }));
        assert!(!holds(Rule::Rating {
            compare: Compare::Exactly,
            stars: 2
        }));
        assert!(holds(Rule::Flag { flag: Flag::Pick }));
        assert!(!holds(Rule::Label {
            label: ColorLabel::Blue
        }));
        assert!(holds(Rule::Edited { edited: true }));
        assert!(holds(Rule::Keyword {
            text: TextMatch::Is,
            value: text(" élan ")
        }));
        assert!(holds(Rule::Keyword {
            text: TextMatch::Contains,
            value: text("EAC")
        }));
        assert!(!holds(Rule::Keyword {
            text: TextMatch::DoesNotContain,
            value: text("beach")
        }));
        assert!(holds(Rule::FileName {
            text: TextMatch::Contains,
            value: text("dsc0")
        }));
        assert!(holds(Rule::Camera {
            text: TextMatch::Contains,
            value: text("ilce-7m2")
        }));
        assert!(holds(Rule::Lens {
            text: TextMatch::DoesNotContain,
            value: text("GM")
        }));
        assert!(!holds(Rule::Lens {
            text: TextMatch::Contains,
            value: text("GM")
        }));
        assert!(holds(Rule::Captured {
            compare: Compare::Exactly,
            date: text("2024-06-15")
        }));
        assert!(holds(Rule::Captured {
            compare: Compare::AtLeast,
            date: text("2024-01-01")
        }));
        assert!(!holds(Rule::Captured {
            compare: Compare::AtMost,
            date: text("2024-06-14")
        }));
        let mut undated = photo();
        undated.captured = None;
        assert!(
            !Rule::Captured {
                compare: Compare::AtMost,
                date: text("2999-01-01")
            }
            .matches(&undated)
        );
    }

    #[test]
    fn rules_combine_with_and_or_not() {
        let p = photo();
        let rules = |matching, rules| SmartRules {
            matching,
            rules,
            ..SmartRules::default()
        };
        let pick = Rule::Flag { flag: Flag::Pick };
        let blue = Rule::Label {
            label: ColorLabel::Blue,
        };
        assert!(!rules(Matching::All, vec![pick.clone(), blue.clone()]).matches(&p));
        assert!(rules(Matching::Any, vec![pick.clone(), blue.clone()]).matches(&p));
        assert!(!rules(Matching::None, vec![pick.clone(), blue.clone()]).matches(&p));
        assert!(rules(Matching::None, vec![blue]).matches(&p));
        assert!(rules(Matching::All, vec![]).matches(&p));
        assert!(!rules(Matching::Any, vec![]).matches(&p));
    }

    #[test]
    fn rules_round_trip_and_newer_ones_are_not_read() {
        let r = SmartRules {
            matching: Matching::Any,
            rules: vec![
                Rule::Rating {
                    compare: Compare::AtLeast,
                    stars: 4,
                },
                Rule::Keyword {
                    text: TextMatch::Is,
                    value: text("Beach"),
                },
            ],
            ..SmartRules::default()
        };
        let json = r.to_json();
        assert!(json.contains("\"field\":\"rating\""), "{json}");
        assert_eq!(SmartRules::from_json(&json), Some(r));
        let newer = json.replace("\"version\":1", "\"version\":2");
        assert_eq!(SmartRules::from_json(&newer), None);
        assert_eq!(SmartRules::from_json("{"), None);
    }
}
