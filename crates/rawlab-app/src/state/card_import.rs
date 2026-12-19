//! The import window's choices: which source, which photos are ticked, copy or add, where
//! copies go, and the texts it shows. Pure, so it is tested without a window.

use std::path::{Path, PathBuf};

use rawlab_core::catalog::{CardPhoto, CopyReport, ImportReport};

/// Copy photos into the library, or add them where they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportMode {
    Copy,
    Add,
}

/// Where copies go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// The library's `Photos` folder, one folder per shooting day.
    ByDate,
    /// One folder the user picked.
    Folder(PathBuf),
}

/// The import window.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportDialog {
    /// Camera cards found among the mounted drives.
    pub cards: Vec<PathBuf>,
    /// The source being shown (a card or a folder).
    pub source: Option<PathBuf>,
    /// The source is being read.
    pub scanning: bool,
    pub photos: Vec<CardPhoto>,
    /// Files on the source that could not be read.
    pub unreadable: Vec<(PathBuf, String)>,
    ticked: Vec<bool>,
    pub mode: ImportMode,
    pub destination: Destination,
}

impl ImportDialog {
    /// A new window for `cards`; copies go to `last_folder` if the user picked one last time.
    pub fn new(cards: Vec<PathBuf>, last_folder: Option<PathBuf>) -> Self {
        Self {
            cards,
            source: None,
            scanning: false,
            photos: Vec::new(),
            unreadable: Vec::new(),
            ticked: Vec::new(),
            mode: ImportMode::Copy,
            destination: last_folder.map_or(Destination::ByDate, Destination::Folder),
        }
    }

    /// The source to show first: the only card, if there is exactly one.
    pub fn first_source(&self) -> Option<PathBuf> {
        match self.cards.as_slice() {
            [card] => Some(card.clone()),
            _ => None,
        }
    }

    /// Start reading `source`.
    pub fn start_scan(&mut self, source: PathBuf) {
        self.source = Some(source);
        self.scanning = true;
        self.photos.clear();
        self.unreadable.clear();
        self.ticked.clear();
    }

    /// The source was read. Photos the library already has start unticked. A result for a
    /// source that is no longer shown is ignored.
    pub fn scanned(&mut self, source: &Path, photos: Vec<CardPhoto>, unreadable: Vec<(PathBuf, String)>) {
        if self.source.as_deref() != Some(source) {
            return;
        }
        self.scanning = false;
        self.ticked = photos.iter().map(|p| !p.already_imported).collect();
        self.photos = photos;
        self.unreadable = unreadable;
    }

    pub fn is_ticked(&self, i: usize) -> bool {
        self.ticked.get(i).copied().unwrap_or(false)
    }

    /// Tick or untick one photo. Photos already in the library stay unticked.
    pub fn set_ticked(&mut self, i: usize, on: bool) {
        let known = self.photos.get(i).is_some_and(|p| p.already_imported);
        if let Some(t) = self.ticked.get_mut(i) {
            *t = on && !known;
        }
    }

    /// Tick every new photo, or none.
    pub fn tick_all(&mut self, on: bool) {
        for i in 0..self.ticked.len() {
            self.set_ticked(i, on);
        }
    }

    /// The ticked photos, in order.
    pub fn selected(&self) -> Vec<CardPhoto> {
        self.photos
            .iter()
            .zip(&self.ticked)
            .filter(|(_, t)| **t)
            .map(|(p, _)| p.clone())
            .collect()
    }

    pub fn can_import(&self) -> bool {
        !self.scanning && self.ticked.iter().any(|t| *t)
    }

    /// "12 of 15 photos selected (240 MB) · 3 already in the library · 1 could not be read".
    pub fn summary(&self) -> String {
        if self.scanning {
            return "Reading...".into();
        }
        if self.source.is_none() {
            return "Choose a card or folder.".into();
        }
        let selected = self.selected();
        let bytes: u64 = selected.iter().map(|p| p.photo.file_size).sum();
        let known = self.photos.iter().filter(|p| p.already_imported).count();
        let mut parts = vec![format!(
            "{} of {} photo{} selected ({})",
            selected.len(),
            self.photos.len(),
            plural(self.photos.len()),
            format_bytes(bytes)
        )];
        if known > 0 {
            parts.push(format!("{known} already in the library"));
        }
        if !self.unreadable.is_empty() {
            parts.push(format!("{} could not be read", self.unreadable.len()));
        }
        parts.join(" · ")
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// "512 KB", "4.9 GB".
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if value >= 10.0 || unit == 0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// How far a copy got, from 0 to 1, by bytes (files can differ a lot in size).
pub fn copy_fraction(bytes_done: u64, total_bytes: u64) -> f32 {
    if total_bytes == 0 {
        return 1.0;
    }
    (bytes_done as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32
}

/// The result line after a copy import, with folders shown relative to `library`:
/// "Copied 212 photos (4.9 GB) to Photos/2026/2026-12-14 · 18 already in the library ·
/// 1 failed: _DSC0003.ARW: card read error".
pub fn copy_status(report: &CopyReport, library: &Path) -> String {
    let n = report.photos.len();
    let first = if report.cancelled {
        format!(
            "Import stopped after {n} photo{} ({})",
            plural(n),
            format_bytes(report.bytes)
        )
    } else {
        format!("Copied {n} photo{} ({})", plural(n), format_bytes(report.bytes))
    };
    let mut parts = vec![match report.folders.len() {
        0 => first,
        1 => {
            let folder = report.folders.iter().next().expect("one folder");
            let shown = folder.strip_prefix(library).unwrap_or(folder);
            format!("{first} to {}", shown.display())
        }
        k => format!("{first} into {k} folders"),
    }];
    if report.skipped > 0 {
        parts.push(format!("{} already in the library", report.skipped));
    }
    if let Some((path, why)) = report.failed.first() {
        let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        parts.push(match report.failed.len() {
            1 => format!("1 failed: {name}: {why}"),
            k => format!("{k} failed (first: {name}: {why})"),
        });
    }
    parts.join(" · ")
}

/// Status line after an import.
pub fn import_status(report: &ImportReport) -> String {
    let existing = report.photos.len() - report.added;
    let mut parts = vec![format!(
        "Imported {} photo{}",
        report.added,
        if report.added == 1 { "" } else { "s" }
    )];
    if existing > 0 {
        parts.push(format!("{existing} already in the catalog"));
    }
    if let Some((path, why)) = report.failed.first() {
        let name = path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        parts.push(match report.failed.len() {
            1 => format!("could not import {name}: {why}"),
            n => format!("{n} could not be imported (first: {name}: {why})"),
        });
    }
    parts.join(" · ")
}
