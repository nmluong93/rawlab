//! A mask's Amount and its Luminance or Color range: which range a mask uses, and the
//! sliders that set it. The math is in `rawlab_core::develop::masks`.

use rawlab_core::recipe::{MaskRange, MaskRefine, mask_limits};

/// Which range a mask is narrowed to (the Range picker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeKind {
    None,
    Luminance,
    Color,
}

impl RangeKind {
    pub const ALL: [RangeKind; 3] = [RangeKind::None, RangeKind::Luminance, RangeKind::Color];

    pub fn label(self) -> &'static str {
        match self {
            RangeKind::None => "None",
            RangeKind::Luminance => "Luminance",
            RangeKind::Color => "Color",
        }
    }

    pub fn of(range: &MaskRange) -> Self {
        match range {
            MaskRange::None => RangeKind::None,
            MaskRange::Luminance { .. } => RangeKind::Luminance,
            MaskRange::Color { .. } => RangeKind::Color,
        }
    }

    /// The range a mask gets when this kind is picked: kept when it is already this kind.
    pub fn range_from(self, current: &MaskRange) -> MaskRange {
        if RangeKind::of(current) == self {
            return *current;
        }
        match self {
            RangeKind::None => MaskRange::None,
            RangeKind::Luminance => MaskRange::LUMINANCE,
            RangeKind::Color => MaskRange::COLOR,
        }
    }
}

/// A slider of a mask's Amount or range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefineParam {
    Amount,
    Low,
    High,
    Smoothness,
    Hue,
    Width,
}

impl RefineParam {
    /// The sliders shown for a mask with this range, in panel order.
    pub fn for_range(range: &MaskRange) -> &'static [RefineParam] {
        match range {
            MaskRange::None => &[RefineParam::Amount],
            MaskRange::Luminance { .. } => &[
                RefineParam::Amount,
                RefineParam::Low,
                RefineParam::High,
                RefineParam::Smoothness,
            ],
            MaskRange::Color { .. } => &[RefineParam::Amount, RefineParam::Hue, RefineParam::Width],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RefineParam::Amount => "Amount",
            RefineParam::Low => "Dark limit",
            RefineParam::High => "Light limit",
            RefineParam::Smoothness => "Smoothness",
            RefineParam::Hue => "Hue",
            RefineParam::Width => "Width",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            RefineParam::Hue => mask_limits::HUE,
            _ => mask_limits::PERCENT,
        }
    }

    /// The value a double-click resets to.
    pub fn default_value(self) -> f32 {
        let (luminance, color) = (MaskRange::LUMINANCE, MaskRange::COLOR);
        match self {
            RefineParam::Amount => MaskRefine::default().amount,
            _ => self
                .get_range(&luminance)
                .or(self.get_range(&color))
                .unwrap_or(0.0),
        }
    }

    /// The one place a refine slider maps to its field; `None` when the mask's range has
    /// no such slider.
    fn field(self, r: &mut MaskRefine) -> Option<&mut f32> {
        match (self, &mut r.range) {
            (RefineParam::Amount, _) => Some(&mut r.amount),
            (RefineParam::Low, MaskRange::Luminance { low, .. }) => Some(low),
            (RefineParam::High, MaskRange::Luminance { high, .. }) => Some(high),
            (RefineParam::Smoothness, MaskRange::Luminance { smoothness, .. }) => Some(smoothness),
            (RefineParam::Hue, MaskRange::Color { hue, .. }) => Some(hue),
            (RefineParam::Width, MaskRange::Color { width, .. }) => Some(width),
            _ => None,
        }
    }

    fn get_range(self, range: &MaskRange) -> Option<f32> {
        let mut r = MaskRefine {
            amount: 0.0,
            range: *range,
        };
        self.field(&mut r)
            .map(|v| *v)
            .filter(|_| self != RefineParam::Amount)
    }

    pub fn get(self, r: &MaskRefine) -> Option<f32> {
        let mut copy = *r;
        self.field(&mut copy).map(|v| *v)
    }

    /// `r` with this slider at `v`, clamped. The dark limit never passes the light limit and
    /// the other way round: the one being moved stops at the other.
    pub fn set(self, r: &MaskRefine, v: f32) -> MaskRefine {
        let (lo, hi) = self.range();
        let mut next = *r;
        let v = match (self, r.range) {
            (RefineParam::Low, MaskRange::Luminance { high, .. }) => v.min(high),
            (RefineParam::High, MaskRange::Luminance { low, .. }) => v.max(low),
            _ => v,
        };
        if let Some(f) = self.field(&mut next) {
            *f = v.clamp(lo, hi);
        }
        next.clamped()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picking_a_kind_keeps_or_starts_a_range() {
        let lum = MaskRange::Luminance {
            low: 10.0,
            high: 40.0,
            smoothness: 5.0,
        };
        assert_eq!(RangeKind::Luminance.range_from(&lum), lum, "kept");
        assert_eq!(RangeKind::Color.range_from(&lum), MaskRange::COLOR);
        assert_eq!(RangeKind::None.range_from(&lum), MaskRange::None);
        for k in RangeKind::ALL {
            assert_eq!(RangeKind::of(&k.range_from(&MaskRange::None)), k);
        }
    }

    #[test]
    fn sliders_follow_the_range_and_map_to_their_fields() {
        let r = MaskRefine {
            amount: 70.0,
            range: MaskRange::Color {
                hue: 200.0,
                width: 40.0,
            },
        };
        let shown = RefineParam::for_range(&r.range);
        assert_eq!(shown, [RefineParam::Amount, RefineParam::Hue, RefineParam::Width]);
        assert_eq!(RefineParam::Hue.get(&r), Some(200.0));
        assert_eq!(RefineParam::Low.get(&r), None, "not a color range slider");
        assert_eq!(
            RefineParam::Low.set(&r, 50.0),
            r,
            "a missing slider changes nothing"
        );
        assert_eq!(
            RefineParam::Width.set(&r, 500.0).range,
            MaskRange::Color {
                hue: 200.0,
                width: 100.0
            }
        );
        assert_eq!(RefineParam::Amount.set(&r, 25.0).amount, 25.0);
        assert_eq!(RefineParam::Amount.default_value(), 100.0);
        assert_eq!(RefineParam::Smoothness.default_value(), 20.0);
        assert_eq!(RefineParam::Hue.default_value(), 30.0);
    }

    #[test]
    fn luminance_limits_do_not_cross() {
        let r = MaskRefine {
            amount: 100.0,
            range: MaskRange::Luminance {
                low: 30.0,
                high: 60.0,
                smoothness: 20.0,
            },
        };
        let low = RefineParam::Low.set(&r, 80.0);
        assert_eq!(RefineParam::Low.get(&low), Some(60.0), "stops at the light limit");
        assert_eq!(RefineParam::High.get(&low), Some(60.0));
        let high = RefineParam::High.set(&r, 5.0);
        assert_eq!(
            RefineParam::High.get(&high),
            Some(30.0),
            "stops at the dark limit"
        );
    }
}
