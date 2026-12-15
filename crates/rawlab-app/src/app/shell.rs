//! [`RawlabApp`]: the window shell. Toolbar, status bar, keyboard shortcuts and background job
//! results; the Library and Develop modules live in `library` and `develop`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rawlab_core::Catalog;
use rawlab_core::export::JpegSettings;
use rawlab_gpu::Engine;

use super::develop::Photo;
use crate::jobs::{Job, Jobs};
use crate::state::{AutoTarget, LibraryState, Module, THUMB_CACHE_CAPACITY, ThumbCache, dialog_stays_open};
use crate::ui::{PanelResponse, PanelState, develop_panel};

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
    /// The catalog, or `None` when it could not be opened (photos still open, unsaved).
    pub(super) catalog: Option<Catalog>,
    pub(super) catalog_path: Option<PathBuf>,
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
        Self::with_catalog(cc, initial_file, super::library::home_catalog_path())
    }

    /// [`Self::new`] with the catalog at `catalog` instead of its default place, so UI tests
    /// and the smoke test never touch the user's catalog.
    pub(crate) fn with_catalog(
        cc: &eframe::CreationContext<'_>,
        initial_file: Option<PathBuf>,
        catalog: Option<PathBuf>,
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
            library: LibraryState::default(),
            thumbs: ThumbCache::new(THUMB_CACHE_CAPACITY),
            confirm_remove: None,
            queued_imports: Default::default(),
            pending_saves: Default::default(),
        };
        app.open_catalog(catalog);
        if let Some(path) = initial_file {
            app.import(vec![path], true, &cc.egui_ctx);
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
                Job::Auto {
                    path,
                    revision,
                    target,
                    result,
                } => {
                    self.auto_running = false;
                    self.auto_finished(path, revision, target, result);
                }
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
            let can_import = self.importing.is_none();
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

impl eframe::App for RawlabApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_jobs(&ctx);
        self.shortcuts(&ctx);
        self.autosave(&ctx);

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui, &ctx));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        match self.module {
            Module::Library => self.library_module(ui, &ctx),
            Module::Develop => self.develop_module(ui),
        }
        if self.export_dialog && self.show_export_dialog(&ctx) {
            let started = self.export(&ctx);
            self.export_dialog = dialog_stays_open(self.export_dialog, started);
        }
    }

    /// Save the open photo's edits and thumbnail before the window closes.
    fn on_exit(&mut self) {
        self.close_photo(None);
    }
}
