//! The screen shown while no library is open, and the File menu that switches libraries.

use std::path::{Path, PathBuf};

use rawlab_core::catalog::{BackupSchedule, KEEP_BACKUPS};

use crate::state::{Gate, gate_text};

/// What the user chose on the library screen or in the File menu.
#[derive(Debug, Clone, PartialEq)]
pub enum LibraryChoice {
    Create,
    Open,
    OpenRecent(PathBuf),
    /// Look for the missing library again (its drive was plugged in).
    TryAgain(PathBuf),
    /// Open a library that another computer seems to hold, after the user confirmed.
    TakeOver(PathBuf),
    Close,
    /// Back up the open library's catalog now.
    BackUpNow,
    /// Write XMP sidecars for the chosen photos.
    SaveMetadata,
    /// Back catalogs up on this schedule from now on.
    BackupSchedule(BackupSchedule),
}

/// The full-window screen for `gate`. `recent` lists libraries to reopen in one click.
pub fn library_gate(
    ui: &mut egui::Ui,
    gate: &Gate,
    recent: &[PathBuf],
    this_host: &str,
    now: i64,
) -> Option<LibraryChoice> {
    let (title, text) = gate_text(gate, this_host, now);
    let mut choice = None;
    ui.vertical_centered(|ui| {
        ui.add_space(ui.available_height() * 0.2);
        ui.set_max_width(520.0);
        ui.heading(title);
        ui.add_space(8.0);
        ui.label(text);
        ui.add_space(16.0);
        match gate {
            Gate::Missing(folder) => {
                if ui.button("Try again").clicked() {
                    choice = Some(LibraryChoice::TryAgain(folder.clone()));
                }
            }
            Gate::Locked(folder, _) => {
                if ui.button("Try again").clicked() {
                    choice = Some(LibraryChoice::TryAgain(folder.clone()));
                }
                if ui
                    .button("Take over the library")
                    .on_hover_text("Only if the other computer is off or rawlab crashed there")
                    .clicked()
                {
                    choice = Some(LibraryChoice::TakeOver(folder.clone()));
                }
            }
            Gate::Choose | Gate::Failed(..) => {}
        }
        ui.add_space(8.0);
        if ui
            .button("Create library...")
            .on_hover_text("Make a new library folder, for example on your external SSD")
            .clicked()
        {
            choice = Some(LibraryChoice::Create);
        }
        if ui
            .button("Open library...")
            .on_hover_text("Open a library folder that already exists")
            .clicked()
        {
            choice = Some(LibraryChoice::Open);
        }
        let others: Vec<&PathBuf> = recent.iter().filter(|p| !gate_names(gate, p)).collect();
        if !others.is_empty() {
            ui.add_space(16.0);
            ui.label("Recent libraries");
            for folder in others {
                if ui.link(folder.display().to_string()).clicked() {
                    choice = Some(LibraryChoice::OpenRecent(folder.clone()));
                }
            }
        }
    });
    choice
}

fn gate_names(gate: &Gate, folder: &Path) -> bool {
    match gate {
        Gate::Missing(f) | Gate::Locked(f, _) | Gate::Failed(f, _) => f == folder,
        Gate::Choose => false,
    }
}

/// The File menu in the toolbar. `open` is the library in use, if any; `busy` disables
/// switching while an import runs.
pub fn library_menu(
    ui: &mut egui::Ui,
    open: Option<&Path>,
    recent: &[PathBuf],
    busy: bool,
    backup: BackupSchedule,
    can_save_metadata: bool,
) -> Option<LibraryChoice> {
    let mut choice = None;
    ui.menu_button("File", |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            if ui.button("Open library...").clicked() {
                choice = Some(LibraryChoice::Open);
            }
            if ui.button("Create library...").clicked() {
                choice = Some(LibraryChoice::Create);
            }
            let others: Vec<&PathBuf> = recent.iter().filter(|p| Some(p.as_path()) != open).collect();
            if !others.is_empty() {
                ui.separator();
                for folder in others {
                    if ui.button(folder.display().to_string()).clicked() {
                        choice = Some(LibraryChoice::OpenRecent(folder.clone()));
                    }
                }
            }
            ui.separator();
            if ui
                .add_enabled(open.is_some(), egui::Button::new("Close library"))
                .on_hover_text("Save everything into the library so its drive can be unplugged")
                .clicked()
            {
                choice = Some(LibraryChoice::Close);
            }
        });
        if busy {
            ui.label("Wait for the import to finish to switch libraries.");
        }
        ui.separator();
        if ui
            .add_enabled(
                can_save_metadata,
                egui::Button::new("Save metadata to files (Cmd+S)"),
            )
            .on_hover_text(
                "Write each chosen photo's rating, label, flag, keywords and edits into an .xmp \
                 file beside its original. The original is not changed, and another app's .xmp \
                 file is never replaced.",
            )
            .clicked()
        {
            choice = Some(LibraryChoice::SaveMetadata);
        }
        if ui
            .add_enabled(open.is_some(), egui::Button::new("Back up catalog now"))
            .on_hover_text(format!(
                "Copy the catalog into the library's Backups folder. The newest {KEEP_BACKUPS} are \
                 kept, each as large as the catalog."
            ))
            .clicked()
        {
            choice = Some(LibraryChoice::BackUpNow);
        }
        ui.menu_button("Back up catalog automatically", |ui| {
            for schedule in BackupSchedule::ALL {
                if ui.radio(backup == schedule, schedule.label()).clicked() {
                    choice = Some(LibraryChoice::BackupSchedule(schedule));
                }
            }
            ui.label(
                egui::RichText::new("Checked when a library opens.")
                    .small()
                    .weak(),
            );
        });
    });
    choice
}
