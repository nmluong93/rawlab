//! Lightroom Develop settings as read from a file: each Camera Raw key and its value, before
//! they are mapped to a recipe.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Most points a point curve may have; Lightroom's editor allows far fewer.
pub(super) const MAX_CURVE_POINTS: usize = 64;

/// One setting's value as Lightroom wrote it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LrValue {
    Number(f64),
    /// Text, including numbers written as text in XMP (`"+0.50"`) and `True` / `False`.
    Text(String),
    /// A point curve: `(x, y)` on 0..255, every coordinate finite (JSON cannot hold others),
    /// at most [`MAX_CURVE_POINTS`] points.
    Points(Vec<[f32; 2]>),
    /// A nested structure (local adjustments, a profile look) that is not read.
    Nested,
}

impl LrValue {
    /// The value as a number: numbers, numeric text (`"+12"`), and `True` / `False` as 1 / 0.
    pub fn number(&self) -> Option<f32> {
        match self {
            LrValue::Number(n) => Some(*n as f32).filter(|v| v.is_finite()),
            LrValue::Text(t) => {
                let t = t.trim();
                match t {
                    "True" | "true" => Some(1.0),
                    "False" | "false" => Some(0.0),
                    _ => t
                        .strip_prefix('+')
                        .unwrap_or(t)
                        .parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite()),
                }
            }
            LrValue::Points(_) | LrValue::Nested => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            LrValue::Text(t) => Some(t),
            _ => None,
        }
    }

    /// Whether the value can change nothing: zero, false or empty.
    pub(super) fn is_zero(&self) -> bool {
        match self {
            LrValue::Text(t) if t.trim().is_empty() => true,
            LrValue::Points(p) => p.is_empty(),
            LrValue::Nested => false,
            v => v.number() == Some(0.0),
        }
    }
}

/// The Develop settings of one preset or photo, by Camera Raw key (`Exposure2012`, ...).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LrSettings(BTreeMap<String, LrValue>);

impl LrSettings {
    pub fn insert(&mut self, key: impl Into<String>, value: LrValue) {
        self.0.insert(key.into(), value);
    }

    pub fn get(&self, key: &str) -> Option<&LrValue> {
        self.0.get(key)
    }

    pub fn number(&self, key: &str) -> Option<f32> {
        self.get(key).and_then(LrValue::number)
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(LrValue::text)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &LrValue)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_from_text_and_booleans() {
        let n = |t: &str| LrValue::Text(t.into()).number();
        assert_eq!(n("+0.50"), Some(0.5));
        assert_eq!(n(" -12 "), Some(-12.0));
        assert_eq!(n("True"), Some(1.0));
        assert_eq!(n("False"), Some(0.0));
        assert_eq!(n("Custom"), None);
        assert_eq!(n("NaN"), None);
        assert_eq!(LrValue::Number(3.0).number(), Some(3.0));
        assert_eq!(LrValue::Nested.number(), None);
    }

    #[test]
    fn zero_values_are_recognized() {
        assert!(LrValue::Text("0".into()).is_zero());
        assert!(LrValue::Number(0.0).is_zero());
        assert!(!LrValue::Text("Medium Contrast".into()).is_zero());
        assert!(!LrValue::Nested.is_zero());
    }

    #[test]
    fn settings_round_trip_through_json() {
        let mut s = LrSettings::default();
        s.insert("Exposure2012", LrValue::Number(0.5));
        s.insert("WhiteBalance", LrValue::Text("As Shot".into()));
        s.insert(
            "ToneCurvePV2012",
            LrValue::Points(vec![[0.0, 0.0], [255.0, 255.0]]),
        );
        s.insert("Look", LrValue::Nested);
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<LrSettings>(&json).unwrap(), s);
    }
}
