//! Export dialog logic: the "Resize to fit" menu, the summary and status lines, and when an
//! export may start.

use rawlab_core::export::{JpegSettings, Resize, export_size, output_size};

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
    format!("{w} x {h} px, quality {}{limit}{too_large}", settings.quality)
}

/// Toolbar text while an export runs. A size limit can take several encodes, so it says so.
pub fn export_status(file: &str, settings: &JpegSettings) -> String {
    match settings.limit_kb {
        Some(kb) => format!("Exporting {file}, finding the best quality under {kb} KB..."),
        None => format!("Exporting {file}..."),
    }
}

/// Whether the export settings window stays open after Export was pressed. It closes only
/// when the export started; a cancelled save dialog or a size error keeps it, with its settings,
/// so the user can fix and retry.
pub fn dialog_stays_open(open: bool, export_started: bool) -> bool {
    open && !export_started
}

/// An export can start when a photo is open and no other export is still running. Two at
/// once would race on the toolbar status and could both write the same file.
pub fn can_start_export(photo_open: bool, exporting: bool) -> bool {
    photo_open && !exporting
}
