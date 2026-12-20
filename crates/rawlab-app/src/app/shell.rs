//! [`RawlabApp`]: the window shell. Toolbar, status bar, keyboard shortcuts and background job
//! results; the Library and Develop modules live in `library` and `develop`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rawlab_core::Catalog;
use rawlab_core::presets::{ExportOptions, ExportPreset, Preset};
use rawlab_gpu::Engine;

use super::develop::Photo;
use super::export::ExportQueue;
use super::library_folder::{computer_name, unix_now};
use super::view::PreviewKey;
use crate::jobs::{Job, Jobs};
use crate::state::{
    CopiedSettings, Gate, GroupChoice, HistogramRequests, KeywordInput, LibraryState, Module, Settings,
    SettingsDialog, THUMB_CACHE_CAPACITY, ThumbCache, ViewState, dialog_stays_open,
};
use crate::ui::{
    LibraryChoice, PanelPhoto, PanelResponse, PanelState, capture_shortcut_key, develop_panel, filmstrip,
    histogram_view, history_panel, library_gate, presets_section, shortcuts_window, view_bar,
};

pub struct RawlabApp {
    pub(super) engine: Engine,
    pub(super) renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
    pub(super) module: Module,
    pub(super) photo: Option<Photo>,
    /// Photos decoded ahead (the neighbours of the open photo), so moving to one is instant.
    pub(super) prefetch: crate::state::Prefetch<crate::jobs::Decoded>,
    /// A photo asked for while it was still being decoded ahead: opened when that finishes.
    pub(super) open_when_prefetched: Option<crate::jobs::OpenRequest>,
    /// The catalog photo being decoded for Develop; its Library thumbnail stands in meanwhile.
    pub(super) opening_id: Option<rawlab_core::PhotoId>,
    /// Counts requests to open a photo; a decode finishing for an older one is dropped.
    pub(super) open_requests: u64,
    /// The open photo's base image being rebuilt for another demosaic: its generation and
    /// the demosaic asked for.
    pub(super) reloading: Option<(u64, rawlab_core::develop::Demosaic)>,
    pub(super) preview: Option<wgpu::Texture>,
    pub(super) preview_id: Option<egui::TextureId>,
    /// What the preview was last rendered for.
    pub(super) rendered: Option<PreviewKey>,
    /// Zoom, Before/After and clipping overlay of the photo view.
    pub(super) view: ViewState,
    /// Photos opened so far; each open photo's generation.
    pub(super) opened: u64,
    /// The Develop histogram of the current photo, once counted.
    pub(super) histogram: Option<rawlab_core::Histogram>,
    pub(super) histogram_requests: HistogramRequests,
    /// Settings copied with Cmd+Shift+C, and the groups ticked last time.
    pub(super) copied: Option<CopiedSettings>,
    pub(super) copy_groups: GroupChoice,
    pub(super) settings_dialog: Option<SettingsDialog>,
    pub(super) presets: Vec<Preset>,
    /// DCP files in the library's Profiles folder.
    pub(super) camera_profiles: Arc<Vec<Arc<rawlab_core::camera_profile::Dcp>>>,
    pub(super) syncing: Option<String>,
    /// The merge running in the background, if any.
    pub(super) merging: Option<crate::state::MergeKind>,
    /// The folder watched for tethered shots, and when it was last looked at.
    pub(super) tether: Option<crate::state::TetherWatch>,
    pub(super) tether_polled: Option<std::time::Instant>,
    /// The name typed for a new snapshot.
    pub(super) snapshot_name: String,
    /// The keyboard shortcuts window is open.
    pub(super) show_shortcuts: bool,
    /// The shortcuts window's key editor.
    pub(super) shortcut_editor: crate::state::ShortcutEditor,
    /// Time from submitting a render until the GPU finished it.
    pub(super) last_render: Arc<Mutex<Option<Duration>>>,
    pub(super) jobs: Jobs,
    /// What is running in the background, shown in the toolbar. Each kind is tracked
    /// separately so one finishing does not hide another.
    pub(super) opening: Option<String>,
    pub(super) exporting: Option<String>,
    pub(super) importing: Option<String>,
    /// The keywords being typed in the Library info panel.
    pub(super) keyword_input: KeywordInput,
    /// An Auto request is running; further requests wait until it reports back.
    pub(super) auto_running: bool,
    pub(super) status: String,
    /// Export settings, folder and file naming, kept for the session.
    pub(super) export_options: ExportOptions,
    pub(super) export_presets: Vec<ExportPreset>,
    /// The name typed for a new export preset.
    pub(super) export_preset_name: String,
    pub(super) export_queue: ExportQueue,
    pub(super) export_dialog: bool,
    /// Develop panel choices that are not part of the recipe.
    pub(super) panel: PanelState,
    /// The open library's catalog, or `None` while no library is open (see `gate`).
    pub(super) catalog: Option<Catalog>,
    pub(super) catalog_path: Option<PathBuf>,
    /// The open library's folder.
    pub(super) library_folder: Option<PathBuf>,
    /// Keeps other computers out of the open library; refreshed by `start_heartbeat`.
    pub(super) lock: super::library_folder::LockState,
    /// The open library's catalog backups.
    pub(super) backup: super::backup::BackupState,
    /// Save metadata to files: whether it runs, and its worker.
    pub(super) sidecars: super::sidecars::SidecarRun,
    /// File > Save metadata to files was chosen; started on the next frame.
    pub(super) save_metadata_requested: bool,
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
    /// The Library loupe (one photo large) and its auto-advance switch.
    pub(super) loupe: crate::state::Loupe,
    /// The Library compare view (two photos side by side).
    pub(super) compare: crate::state::Compare,
    /// The compare view's renders of photos with their edits.
    pub(super) compare_renders: ThumbCache<egui::TextureHandle>,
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
            view: ViewState::default(),
            opened: 0,
            histogram: None,
            histogram_requests: HistogramRequests::default(),
            show_shortcuts: false,
            shortcut_editor: Default::default(),
            copied: None,
            copy_groups: GroupChoice::default(),
            settings_dialog: None,
            presets: Vec::new(),
            camera_profiles: Arc::default(),
            syncing: None,
            merging: None,
            tether: None,
            tether_polled: None,
            last_render: Arc::new(Mutex::new(None)),
            jobs: Jobs::new(),
            opening: None,
            prefetch: Default::default(),
            open_when_prefetched: None,
            opening_id: None,
            open_requests: 0,
            reloading: None,
            exporting: None,
            importing: None,
            keyword_input: KeywordInput::default(),
            auto_running: false,
            status: String::new(),
            export_options: ExportOptions::default(),
            export_presets: Vec::new(),
            export_preset_name: String::new(),
            snapshot_name: String::new(),
            export_queue: ExportQueue::default(),
            export_dialog: false,
            panel: PanelState::default(),
            catalog: None,
            catalog_path: None,
            library_folder: None,
            lock: Default::default(),
            backup: Default::default(),
            sidecars: Default::default(),
            save_metadata_requested: false,
            gate: None,
            settings: Settings::default(),
            settings_path: None,
            host: computer_name(),
            import_dialog: None,
            import_previews: ThumbCache::new(1),
            copying: None,
            library: LibraryState::default(),
            loupe: Default::default(),
            compare: Default::default(),
            compare_renders: ThumbCache::new(crate::state::COMPARE_CACHE_CAPACITY),
            thumbs: ThumbCache::new(THUMB_CACHE_CAPACITY),
            confirm_remove: None,
            queued_imports: Default::default(),
            pending_saves: Default::default(),
        };
        match library {
            Some(parent) => app.open_library_in(&parent),
            None => app.open_startup_library(),
        }
        app.reload_presets();
        app.reload_export_presets();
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
                Job::Decoded(request_number, request, result) => {
                    self.decode_finished(request_number, request, result, ctx);
                }
                Job::Prefetched(path, result) => self.prefetched(path, result, ctx),
                Job::Reloaded(generation, demosaic, result) => self.reloaded(generation, demosaic, result),
                Job::Exported(name, result) => self.export_finished(name, result, ctx),
                Job::Imported { open_first, result } => {
                    self.importing = None;
                    self.import_finished(open_first, result, ctx);
                }
                Job::LightroomImported(result) => self.lightroom_catalog_imported(result),
                Job::Thumbnails(thumbs) => self.thumbnails_loaded(thumbs, ctx),
                Job::ThumbnailRendered(id, result) => self.thumbnail_rendered(id, result),
                Job::CompareRendered(load, result) => self.compare_rendered(load, result, ctx),
                Job::RecipeSaved(id, ticket, result) => self.recipe_saved(id, ticket, result),
                Job::Histogram(key, result) => self.histogram_counted(key, result),
                Job::Straightened(generation, angle) => self.straightened(generation, angle),
                Job::Synced(done, failed) => self.synced(done, failed),
                Job::Merged(kind, result) => self.merge_finished(kind, result),
                Job::AiMasked(generation, target, result) => self.ai_mask_found(generation, target, result),
                Job::LockRefreshed(folder, result) => self.lock_refreshed(folder, result),
                Job::SidecarsWritten { run, report } => self.sidecars_written(run, report),
                Job::BackedUp {
                    run,
                    folder,
                    manual,
                    result,
                } => self.backed_up(run, &folder, manual, result),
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

    fn develop_module(&mut self, ui: &mut egui::Ui) {
        self.update_histogram(ui.ctx());
        let mut panel_response = PanelResponse::default();
        let mut preset_action = None;
        egui::Panel::right("develop")
            .resizable(true)
            .default_size(320.0)
            .drag_to_open(false)
            .show_collapsible(ui, &mut self.settings.panels.right, |ui| {
                histogram_view(ui, self.histogram.as_ref(), &mut self.view.clipping);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    preset_action = presets_section(ui, &self.presets);
                    let dcp_names: Vec<String> = self
                        .photo
                        .as_ref()
                        .map(|p| p.frame.camera_profiles.iter().map(|c| c.name.clone()).collect())
                        .unwrap_or_default();
                    panel_response = develop_panel(
                        ui,
                        self.photo.as_mut().map(|p| PanelPhoto {
                            editor: &mut p.state,
                            lens: &p.frame.lens,
                            display: p.frame.display_size(),
                            dcp_names: &dcp_names,
                        }),
                        &mut self.panel,
                    );
                });
            });
        if let Some(a) = preset_action {
            self.preset_action(a);
        }
        let mut history_action = None;
        if let Some(photo) = &self.photo {
            let can_snapshot = photo.id.is_some() && self.catalog.is_some();
            egui::Panel::left("history")
                .resizable(true)
                .default_size(200.0)
                .drag_to_open(false)
                .show_collapsible(ui, &mut self.settings.panels.left, |ui| {
                    history_action = history_panel(
                        ui,
                        &photo.state,
                        &photo.snapshots,
                        &mut self.snapshot_name,
                        can_snapshot,
                    );
                });
        }
        if let Some(a) = history_action {
            self.history_action(a);
        }
        if panel_response.import_profile {
            self.import_camera_profile();
        }
        if panel_response.auto_straighten {
            self.auto_straighten(ui.ctx());
        }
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
        if self.photo.is_some() {
            egui::Panel::top("view bar").show(ui, |ui| view_bar(ui, &mut self.view));
        }
        if !self.library.photos().is_empty() {
            let current = self.photo.as_ref().and_then(|p| p.id);
            let out = egui::Panel::bottom("filmstrip")
                .resizable(false)
                .show_collapsible(ui, &mut self.settings.panels.filmstrip, |ui| {
                    filmstrip(ui, &self.library, &mut self.thumbs, current)
                })
                .map(|r| r.inner);
            if let Some(out) = out {
                self.load_thumbnails(&out.want_thumbs, ui.ctx());
                if let Some(id) = out.open {
                    self.open_photo(id, ui.ctx());
                }
            }
        }
        egui::CentralPanel::default().show(ui, |ui| self.photo_view(ui));
    }
}

impl RawlabApp {
    pub(super) fn library_choice(&mut self, choice: LibraryChoice) {
        match choice {
            LibraryChoice::Create => self.pick_and_create_library(),
            LibraryChoice::Open => self.pick_and_open_library(),
            LibraryChoice::OpenRecent(folder) => self.open_library(&folder, false),
            LibraryChoice::TryAgain(folder) => self.find_and_open_library(&folder),
            LibraryChoice::TakeOver(folder) => self.open_library(&folder, true),
            LibraryChoice::Close => self.close_library_and_forget(),
            LibraryChoice::BackUpNow => self.back_up_catalog_now(),
            LibraryChoice::SaveMetadata => self.save_metadata_requested = true,
            LibraryChoice::BackupSchedule(schedule) => {
                self.settings.backup = schedule;
                self.save_settings();
            }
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
        // Tab, the Panels menu or dragging a panel shut can change which panels show.
        let panels = self.settings.panels;
        if capture_shortcut_key(&ctx, &mut self.settings.shortcuts, &mut self.shortcut_editor) {
            self.save_settings();
        }
        self.shortcuts(&ctx);
        self.autosave(&ctx);
        self.reload_if_demosaic_changed(&ctx);
        self.start_heartbeat(&ctx);
        self.start_due_backup(&ctx);
        self.tether_tick(&ctx, false);
        self.start_ai_mask(&ctx);
        if std::mem::take(&mut self.save_metadata_requested) {
            self.save_metadata_to_files(&ctx);
        }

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
        if self.settings.panels != panels {
            self.save_settings();
        }
        if shortcuts_window(
            &ctx,
            &mut self.show_shortcuts,
            &mut self.settings.shortcuts,
            &mut self.shortcut_editor,
        ) {
            self.save_settings();
        }
        self.show_settings_dialog(&ctx);
        self.import_window(&ctx);
        if self.export_dialog && self.show_export_dialog(&ctx) {
            let started = self.start_export(&ctx);
            self.export_dialog = dialog_stays_open(self.export_dialog, started);
        }
    }

    /// Save the open photo's edits and thumbnail, and leave the library complete and
    /// unlocked, before the window closes.
    fn on_exit(&mut self) {
        self.close_library();
    }
}
