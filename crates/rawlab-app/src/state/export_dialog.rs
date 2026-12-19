//! Export dialog logic: the "Resize to fit" menu, the summary and status lines, and when an
//! export may start.

use rawlab_core::export::{JpegSettings, OutputSpace, Resize, export_size, output_size};

/// The choices in the export dialog's "Resize to fit" menu, in Lightroom's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeKind {
    WidthHeight,
    Dimensions,
    LongEdge,
    ShortEdge,
    Megapixels,
    Percentage,
}

impl ResizeKind {
    pub const ALL: [ResizeKind; 6] = [
        ResizeKind::WidthHeight,
        ResizeKind::Dimensions,
        ResizeKind::LongEdge,
        ResizeKind::ShortEdge,
        ResizeKind::Megapixels,
        ResizeKind::Percentage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ResizeKind::WidthHeight => "Width & Height",
            ResizeKind::Dimensions => "Dimensions",
            ResizeKind::LongEdge => "Long Edge",
            ResizeKind::ShortEdge => "Short Edge",
            ResizeKind::Megapixels => "Megapixels",
            ResizeKind::Percentage => "Percentage",
        }
    }

    pub fn of(r: Resize) -> Option<ResizeKind> {
        Some(match r {
            Resize::None => return None,
            Resize::WidthHeight { .. } => ResizeKind::WidthHeight,
            Resize::Dimensions { .. } => ResizeKind::Dimensions,
            Resize::LongEdge(_) => ResizeKind::LongEdge,
            Resize::ShortEdge(_) => ResizeKind::ShortEdge,
            Resize::Megapixels(_) => ResizeKind::Megapixels,
            Resize::Percentage(_) => ResizeKind::Percentage,
        })
    }

    /// The resize for this menu choice, with Lightroom's starting values.
    pub fn default_resize(self) -> Resize {
        match self {
            ResizeKind::WidthHeight => Resize::WidthHeight {
                width: 2048,
                height: 2048,
            },
            ResizeKind::Dimensions => Resize::Dimensions {
                long: 2048,
                short: 1365,
            },
            ResizeKind::LongEdge => Resize::LongEdge(2048),
            ResizeKind::ShortEdge => Resize::ShortEdge(1365),
            ResizeKind::Megapixels => Resize::Megapixels(4.0),
            ResizeKind::Percentage => Resize::Percentage(50.0),
        }
    }
}

/// Turn "Resize to fit" on or off, or switch its menu choice. Keeps the current values when the
/// choice does not change.
pub fn set_resize(current: Resize, kind: Option<ResizeKind>) -> Resize {
    match kind {
        None => Resize::None,
        Some(k) if ResizeKind::of(current) == Some(k) => current,
        Some(k) => k.default_resize(),
    }
}

/// One line for the export dialog: what the file will look like.
pub fn export_summary(settings: &JpegSettings, full_size: (u32, u32)) -> String {
    let (w, h) = output_size(full_size, settings.resize, settings.dont_enlarge);
    let limit = settings
        .limit_kb
        .map(|kb| format!(", at most {kb} KB"))
        .unwrap_or_default();
    let too_large = if export_size(full_size, settings).is_err() {
        " (too large for JPEG, max 65535 px)"
    } else {
        ""
    };
    let space = space_note(settings);
    format!(
        "{w} x {h} px, quality {}{space}{limit}{too_large}",
        settings.quality
    )
}

/// ", Display P3" for a color space other than sRGB, which most files use.
fn space_note(settings: &JpegSettings) -> String {
    match settings.color_space {
        OutputSpace::Srgb => String::new(),
        other => format!(", {}", other.label()),
    }
}

/// One line for the export dialog when several photos (sizes differ) are exported.
pub fn batch_summary(settings: &JpegSettings, count: usize) -> String {
    let size = match settings.resize {
        Resize::None => "full size".to_string(),
        Resize::WidthHeight { width, height } => format!("fit in {width} x {height} px"),
        Resize::Dimensions { long, short } => format!("fit in {long} x {short} px"),
        Resize::LongEdge(n) => format!("long edge {n} px"),
        Resize::ShortEdge(n) => format!("short edge {n} px"),
        Resize::Megapixels(mp) => format!("{mp} MP"),
        Resize::Percentage(p) => format!("{p}%"),
    };
    let limit = settings
        .limit_kb
        .map(|kb| format!(", at most {kb} KB"))
        .unwrap_or_default();
    let space = space_note(settings);
    format!(
        "{count} photos, {size}, quality {}{space}{limit}",
        settings.quality
    )
}

/// Whether the export settings window stays open after Export was pressed. It closes only
/// when the export started; a cancelled save dialog or a size error keeps it, with its settings,
/// so the user can fix and retry.
pub fn dialog_stays_open(open: bool, export_started: bool) -> bool {
    open && !export_started
}

/// An export can start when there is a photo to export and no other export is still running. Two at
/// once would race on the toolbar status and could both write the same file.
pub fn can_start_export(has_photos: bool, exporting: bool) -> bool {
    has_photos && !exporting
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_summary_describes_the_resize() {
        let mut s = JpegSettings {
            quality: 80,
            ..JpegSettings::default()
        };
        assert_eq!(batch_summary(&s, 3), "3 photos, full size, quality 80");
        s.resize = Resize::LongEdge(2048);
        s.limit_kb = Some(900);
        assert_eq!(
            batch_summary(&s, 2),
            "2 photos, long edge 2048 px, quality 80, at most 900 KB"
        );
        s.resize = Resize::Percentage(50.0);
        assert_eq!(batch_summary(&s, 2), "2 photos, 50%, quality 80, at most 900 KB");
        s.color_space = OutputSpace::AdobeRgb;
        assert_eq!(
            batch_summary(&s, 2),
            "2 photos, 50%, quality 80, Adobe RGB (1998), at most 900 KB"
        );
        assert_eq!(
            export_summary(&s, (6000, 4000)),
            "3000 x 2000 px, quality 80, Adobe RGB (1998), at most 900 KB"
        );
    }
}
