//! White balance choices of the Basic panel: what the menu shows for a white balance, and the
//! History label of a pick.

use rawlab_core::WhiteBalance;
use rawlab_core::develop::WbPreset;

/// The menu's text for a white balance: As Shot, a preset's name, or Custom.
pub fn wb_label(wb: &WhiteBalance) -> &'static str {
    match wb {
        WhiteBalance::AsShot => "As Shot",
        other => WbPreset::of(other).map_or("Custom", WbPreset::label),
    }
}

/// History label for a white balance set from the menu or the eyedropper.
pub fn wb_step_label(source: &str) -> String {
    format!("White Balance: {source}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_name_presets_and_custom() {
        assert_eq!(wb_label(&WhiteBalance::AsShot), "As Shot");
        assert_eq!(wb_label(&WbPreset::Tungsten.white_balance()), "Tungsten");
        let custom = WhiteBalance::Custom {
            temperature: 5123.0,
            tint: 3.0,
        };
        assert_eq!(wb_label(&custom), "Custom");
        assert_eq!(wb_step_label("Eyedropper"), "White Balance: Eyedropper");
    }
}
