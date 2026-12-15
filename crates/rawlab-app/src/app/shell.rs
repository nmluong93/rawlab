//! [`RawlabApp`]: the window shell. Toolbar, status bar, keyboard shortcuts and background job
//! results; the Library and Develop modules live in `library` and `develop`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rawlab_core::Catalog;
use rawlab_core::export::JpegSettings;
use rawlab_gpu::Engine;

use super::develop::Photo;
use super::library_folder::{computer_name, unix_now};
use crate::jobs::{Job, Jobs};
use crate::state::{
    AutoTarget, Gate, LibraryState, Module, Settings, THUMB_CACHE_CAPACITY, ThumbCache, dialog_stays_open,
};
use crate::ui::{LibraryChoice, PanelResponse, PanelState, develop_panel, library_gate, library_menu};

pub struct RawlabApp {
    pub(super) engine: Engine,
    pub(super) renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
    pub(super) module: Module,
    pub(super) photo: Option<Photo>,
    pub(super) preview: Option<wgpu::Texture>,
    pub(super) preview_id: Option<egui::TextureId>,
    /// Revision and size the preview was last rendered for.
    pub(super) rendered: Option<(u64, (u32, u32))>,
    /// Time from submitting a render until the GPU finished it.
    pub(super) last_render: Arc<Mutex<Option<Duration>>>,
    pub(super) jobs: Jobs,
    /// What is running in the background, shown in the toolbar. Each kind is tracked
    /// separately so one finishing does not hide another.
    pub(super) opening: Option<String>,
    pub(super) exporting: Option<String>,
    pub(super) importing: Option<String>,
    /// An Auto request is running; further requests wait until it reports back.
    pub(super) auto_running: bool,
    pub(super) status: String,
    /// JPEG export settings, kept for the session.
    pub(super) export_settings: JpegSettings,
    pub(super) export_dialog: bool,
    /// Develop panel choices that are not part of the recipe.
    pub(super) panel: PanelState,
    /// The open library's catalog, or `None` while no library is open (see `gate`).
    pub(super) catalog: Option<Catalog>,
    pub(super) catalog_path: Option<PathBuf>,
    /// The open library's folder.
    pub(super) library_folder: Option<PathBuf>,
    /// Keeps other computers out of the open library; refreshed by `refresh_lock`.
    pub(super) lock: Option<rawlab_core::catalog::LibraryLock>,
    /// When the lock is next refreshed (Unix seconds).
    pub(super) lock_due: i64,
    /// A lock refresh is running on a worker.
    pub(super) lock_refreshing: bool,
    /// The library's drive went away; reported once until it is back.
    pub(super) disconnected: bool,
    /// Why no library is open, shown instead of the modules; `None` while one is open.
    pub(super) gate: Option<Gate>,
    /// This computer's settings (last and recent libraries) and where they are saved.
    pub(super) settings: Settings,
    pub(super) settings_path: Option<PathBuf>,
    /// This computer's name, written into the library lock.
    pub(super) host: String,
    /// The import window, while open, and its preview textures.
    pub(super) import_dialog: Option<crate::state::ImportDialog>,
    pub(super) import_previews: ThumbCache<egui::TextureHandle>,
    /// A copy import running in the background.
    pub(super) copying: Option<super::card_import::CopyRun>,
    pub(super) library: LibraryState,
    pub(super) thumbs: ThumbCache<egui::TextureHandle>,
    /// A photo waiting for the user to confirm its removal from the catalog.
    pub(super) confirm_remove: Option<rawlab_core::PhotoId>,
    /// Edits handed to save workers that have not reported yet; reopening a photo starts from
    /// these rather than the catalog's older copy.
    pub(super) pending_saves: crate::state::PendingSaves,
    /// Imports asked for while another was running (files or folders, and whether to open the
    /// first photo), started in order as each one finishes.
    pub(super) queued_imports: std::collections::VecDeque<(Vec<PathBuf>, bool)>,
}

impl RawlabApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_file: Option<PathBuf>) -> anyhow::Result<Self> {
        Self::with_library(cc, initial_file, None)
    }

    /// [`Self::new`], but with `library: Some(parent)` it opens a library inside `parent`
    /// (created if needed) instead of this computer's last one, without reading or saving
    /// settings, so UI tests and the smoke test never touch the user's library.
    pub(crate) fn with_library(
        cc: &eframe::CreationContext<'_>,
        initial_file: Option<PathBuf>,
        library: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let rs = cc
            .wgpu_render_state
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("rawlab needs the wgpu renderer"))?;
        let mut app = Self {
            engine: Engine::new(rs.device.clone(), rs.queue.clone()),
            renderer: rs.renderer.clone(),
            module: Module::Library,
            photo: None,
            preview: None,
            preview_id: None,
            rendered: None,
            last_render: Arc::new(Mutex::new(None)),
            jobs: Jobs::new(),
            opening: None,
            exporting: None,
            importing: None,
            auto_running: false,
            status: String::new(),
            export_settings: JpegSettings::default(),
            export_dialog: false,
            panel: PanelState::default(),
            catalog: None,
            catalog_path: None,
            library_folder: None,
            lock: None,
            lock_due: 0,
            lock_refreshing: false,
            disconnected: false,
            gate: None,
            settings: Settings::default(),
            settings_path: None,
            host: computer_name(),
            import_dialog: None,
            import_previews: ThumbCache::new(1),
            copying: None,
            library: LibraryState::default(),
            thumbs: ThumbCache::new(THUMB_CACHE_CAPACITY),
            confirm_remove: None,
            queued_imports: Default::default(),
            pending_saves: Default::default(),
        };
        match library {
            Some(parent) => app.open_library_in(&parent),
            None => app.open_startup_library(),
        }
        if let Some(path) = initial_file {
            if app.catalog.is_some() {
                app.import(vec![path], true, &cc.egui_ctx);
            } else {
                app.status = format!("Open a library first to import {}.", path.display());
            }
        }
        Ok(app)
    }

    fn poll_jobs(&mut self, ctx: &egui::Context) {
        let finished: Vec<Job> = self.jobs.finished().collect();
        for job in finished {
            match job {
                Job::Decoded(request, result) => {
                    self.opening = None;
                    self.photo_decoded(request, result, ctx);
                }
                Job::Exported(result) => {
                    self.exporting = None;
                    self.export_finished(result);
                }
                Job::Imported { open_first, result } => {
                    self.importing = None;
                    self.import_finished(open_first, result, ctx);
                }
                Job::Thumbnails(thumbs) => self.thumbnails_loaded(thumbs, ctx),
                Job::ThumbnailRendered(id, result) => self.thumbnail_rendered(id, result),
                Job::RecipeSaved(id, ticket, result) => self.recipe_saved(id, ticket, result),
                Job::LockRefreshed(folder, result) => self.lock_refreshed(folder, result),
                Job::Auto {
                    path,
                    revision,
                    target,
                    result,
                } => {
                    self.auto_running = false;
                    self.auto_finished(path, revision, target, result);
                }
                Job::CardScanned(source, result) => self.card_scanned(source, result),
                Job::Copied(report) => self.copy_finished(*report),
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let (open, import, export, redo, undo, library, develop, auto_wb, auto) = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut, Modifiers};
            let cmd = Modifiers::COMMAND;
            // Lightroom's G (grid) and D (develop), only while no text field has focus.
            let mut letter = |k| !typing && i.consume_key(Modifiers::NONE, k);
            let (g, d) = (letter(Key::G), letter(Key::D));
            (
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::O)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::I)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::E)),
                // Redo first: egui matches Cmd+Z even when Shift is also held.
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Z)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Z)),
                g,
                d,
                // Auto white balance first, for the same reason as redo.
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::U)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::U)),
            )
        });
        if open {
            self.pick_and_open(ctx);
        }
        if import {
            self.pick_and_import(false, ctx);
        }
        if library {
            self.show_library(ctx);
        }
        if develop {
            self.show_develop();
        }
        if export && self.photo.is_some() {
            self.export_dialog = true;
        }
        if self.module == Module::Develop {
            if auto_wb {
                self.start_auto(AutoTarget::WhiteBalance, ctx);
            } else if auto {
                self.start_auto(AutoTarget::Tone, ctx);
            }
        }
        if let Some(p) = &mut self.photo
            && self.module == Module::Develop
        {
            if redo {
                p.state.redo();
            } else if undo {
                p.state.undo();
            }
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.horizontal(|ui| {
            let busy = self.importing.is_some() || self.copying.is_some();
            if let Some(choice) =
                library_menu(ui, self.library_folder.as_deref(), &self.settings.recent, busy)
            {
                self.library_choice(choice);
            }
            if self.gate.is_some() {
                return;
            }
            ui.separator();
            if ui
                .selectable_label(self.module == Module::Library, "Library")
                .on_hover_text("Browse the catalog (G)")
                .clicked()
            {
                self.show_library(ctx);
            }
            let develop = ui.add_enabled(
                self.photo.is_some(),
                egui::Button::selectable(self.module == Module::Develop, "Develop"),
            );
            if develop.on_hover_text("Edit the open photo (D)").clicked() {
                self.show_develop();
            }
            ui.separator();
            let can_import = self.importing.is_none() && self.copying.is_none();
            if ui
                .add_enabled(can_import, egui::Button::new("Import..."))
                .on_hover_text("Copy photos from a camera card into the library, or add them in place")
                .clicked()
            {
                self.open_import_window(ctx);
            }
            if ui
                .add_enabled(can_import, egui::Button::new("Import photos..."))
                .on_hover_text("Add RAW files to the catalog (Cmd+Shift+I)")
                .clicked()
            {
                self.pick_and_import(false, ctx);
            }
            if ui
                .add_enabled(can_import, egui::Button::new("Import folder..."))
                .on_hover_text("Add every RAW file in a folder and its subfolders")
                .clicked()
            {
                self.pick_and_import(true, ctx);
            }
            if ui
                .add_enabled(self.photo.is_some(), egui::Button::new("Export JPEG..."))
                .clicked()
            {
                self.export_dialog = true;
            }
            self.copy_progress(ui);
            for b in [&self.importing, &self.opening, &self.exporting]
                .into_iter()
                .flatten()
            {
                ui.spinner();
                ui.label(b);
            }
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(&self.status);
            if self.gate.is_some() {
                return;
            }
            if self.module == Module::Library {
                ui.separator();
                ui.label(format!("{} photos in the catalog", self.library.photos().len()));
                return;
            }
            if let Some(d) = *self.last_render.lock().expect("timing lock") {
                ui.separator();
                ui.label(format!("render {:.1} ms", d.as_secs_f64() * 1000.0));
            }
            if let Some(p) = &self.photo {
                ui.separator();
                ui.label(format!(
                    "GPU image {} MB · decode {} ms",
                    p.image.gpu_bytes() / 1_000_000,
                    p.decode_time.as_millis()
                ));
            }
        });
    }

    fn develop_module(&mut self, ui: &mut egui::Ui) {
        let mut panel_response = PanelResponse::default();
        egui::Panel::right("develop")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    panel_response = develop_panel(
                        ui,
                        self.photo.as_mut().map(|p| (&mut p.state, &p.frame.lens)),
                        &mut self.panel,
                    );
                });
            });
        // Once per photo; the engine does nothing when the guides already exist.
        if panel_response.prepare_guides
            && let Some(photo) = &self.photo
        {
            self.engine.prepare_guides(&photo.image);
        }
        if let Some(target) = panel_response.auto {
            let ctx = ui.ctx().clone();
            self.start_auto(target, &ctx);
        }
        egui::CentralPanel::default().show(ui, |ui| self.photo_view(ui));
    }
}

impl RawlabApp {
    fn library_choice(&mut self, choice: LibraryChoice) {
        match choice {
            LibraryChoice::Create => self.pick_and_create_library(),
            LibraryChoice::Open => self.pick_and_open_library(),
            LibraryChoice::OpenRecent(folder) => self.open_library(&folder, false),
            LibraryChoice::TryAgain(folder) => self.find_and_open_library(&folder),
            LibraryChoice::TakeOver(folder) => self.open_library(&folder, true),
            LibraryChoice::Close => self.close_library_and_forget(),
        }
    }

    fn gate_screen(&mut self, ui: &mut egui::Ui) {
        let Some(gate) = &self.gate else { return };
        let mut choice = None;
        egui::CentralPanel::default().show(ui, |ui| {
            choice = library_gate(ui, gate, &self.settings.recent, &self.host, unix_now());
        });
        if let Some(choice) = choice {
            self.library_choice(choice);
        }
    }
}

impl eframe::App for RawlabApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_jobs(&ctx);
        self.shortcuts(&ctx);
        self.autosave(&ctx);
        self.refresh_lock(&ctx);

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui, &ctx));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        if self.gate.is_some() {
            self.gate_screen(ui);
            return;
        }
        match self.module {
            Module::Library => self.library_module(ui, &ctx),
            Module::Develop => self.develop_module(ui),
        }
        self.import_window(&ctx);
        if self.export_dialog && self.show_export_dialog(&ctx) {
            let started = self.export(&ctx);
            self.export_dialog = dialog_stays_open(self.export_dialog, started);
        }
    }

    /// Save the open photo's edits and thumbnail, and leave the library complete and
    /// unlocked, before the window closes.
    fn on_exit(&mut self) {
        self.close_library();
    }
}
