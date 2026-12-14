//! The window shell: toolbar, status bar, background jobs and the photo view. Panels and
//! widgets live in `ui`; all image work goes through `rawlab_gpu::Engine`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rawlab_core::export::{
    JpegSettings, PixelLayout, export_size, lightroom_quality_to_encoder, write_jpeg_with_settings,
};
use rawlab_core::{AnalysisProxy, DevelopParams, RawFrame, as_shot_temp_tint};
use rawlab_gpu::{Engine, GpuImage};

use crate::jobs::{Job, Jobs};
use crate::state::{
    AutoTarget, EditorState, can_start_export, default_export_path, dialog_stays_open, export_status,
    open_dialog_extensions, preview_size, run_auto,
};
use crate::ui::{PanelResponse, PanelState, develop_panel, export_dialog};

struct Photo {
    path: PathBuf,
    /// Metadata only: the sensor samples are dropped once the photo is on the GPU.
    frame: RawFrame,
    /// Small linear copy of the photo that Auto analyses.
    proxy: Arc<AnalysisProxy>,
    /// Shared with the export thread, which renders the full-size image off the UI thread.
    image: Arc<GpuImage>,
    state: EditorState,
    decode_time: Duration,
}

pub struct RawlabApp {
    engine: Engine,
    renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
    photo: Option<Photo>,
    preview: Option<wgpu::Texture>,
    preview_id: Option<egui::TextureId>,
    /// Revision and size the preview was last rendered for.
    rendered: Option<(u64, (u32, u32))>,
    /// Time from submitting a render until the GPU finished it.
    last_render: Arc<Mutex<Option<Duration>>>,
    jobs: Jobs,
    /// What is running in the background, shown in the toolbar. Opening and exporting are
    /// tracked separately so one finishing does not hide the other.
    opening: Option<String>,
    exporting: Option<String>,
    /// An Auto request is running; further requests wait until it reports back.
    auto_running: bool,
    status: String,
    /// JPEG export settings, kept for the session.
    export_settings: JpegSettings,
    export_dialog: bool,
    /// Develop panel choices that are not part of the recipe.
    panel: PanelState,
}

impl RawlabApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_file: Option<PathBuf>) -> anyhow::Result<Self> {
        let rs = cc
            .wgpu_render_state
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("rawlab needs the wgpu renderer"))?;
        let mut app = Self {
            engine: Engine::new(rs.device.clone(), rs.queue.clone()),
            renderer: rs.renderer.clone(),
            photo: None,
            preview: None,
            preview_id: None,
            rendered: None,
            last_render: Arc::new(Mutex::new(None)),
            jobs: Jobs::new(),
            opening: None,
            exporting: None,
            auto_running: false,
            status: "Open a RAW file to start (Cmd+O).".into(),
            export_settings: JpegSettings::default(),
            export_dialog: false,
            panel: PanelState::default(),
        };
        if let Some(path) = initial_file {
            app.open(path, &cc.egui_ctx);
        }
        Ok(app)
    }

    fn open(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.opening = Some(format!("Opening {}...", file_name(&path)));
        self.jobs.spawn(ctx, move || {
            let t = Instant::now();
            let result = rawlab_core::decode_file(&path)
                .map(|f| {
                    // Built here, while the sensor data is still in memory.
                    let proxy = Arc::new(AnalysisProxy::from_frame(&f));
                    (Box::new(f), proxy, t.elapsed())
                })
                .map_err(|e| e.to_string());
            Job::Decoded(path, result)
        });
    }

    /// Ask where to save and start the export. Returns true when the export job started, so the
    /// settings dialog can stay open after a cancelled save dialog or a size error.
    fn export(&mut self, ctx: &egui::Context) -> bool {
        if !can_start_export(self.photo.is_some(), self.exporting.is_some()) {
            return false;
        }
        let Some(photo) = &self.photo else { return false };
        let settings = self.export_settings;
        // Check the size first, so an impossible size fails before the save dialog or render.
        let size = match export_size(photo.image.display_size(), &settings) {
            Ok(size) => size,
            Err(e) => {
                self.status = format!("Export failed: {e}");
                return false;
            }
        };
        let suggested = default_export_path(&photo.path);
        let Some(target) = rfd::FileDialog::new()
            .set_directory(suggested.parent().unwrap_or(Path::new(".")))
            .set_file_name(file_name(&suggested))
            .add_filter("JPEG", &["jpg", "jpeg"])
            .save_file()
        else {
            return false;
        };
        let params = DevelopParams::resolve(&photo.frame, photo.state.recipe());
        let image = photo.image.clone();
        let engine = self.engine.clone();
        self.exporting = Some(export_status(&file_name(&target), &settings));
        // The render waits for the GPU and reads back every pixel, so it runs on the worker
        // thread with the JPEG encode. The UI keeps drawing and shows the spinner.
        self.jobs.spawn(ctx, move || {
            let r = engine
                .render_rgba(&image, &params, size)
                .map_err(|e| e.to_string())
                .and_then(|(w, h, px)| {
                    write_jpeg_with_settings(&target, w, h, &px, PixelLayout::Rgba8, &settings)
                        .map_err(|e| e.to_string())
                })
                .map(|q| {
                    let lowered = q < lightroom_quality_to_encoder(settings.quality);
                    (target, lowered.then_some(q))
                });
            Job::Exported(r)
        });
        true
    }

    /// Show the export settings window. Returns true when the user pressed Export.
    fn show_export_dialog(&mut self, ctx: &egui::Context) -> bool {
        let Some(photo) = &self.photo else {
            self.export_dialog = false;
            return false;
        };
        let full = photo.image.display_size();
        let busy = self.exporting.is_some();
        export_dialog(
            ctx,
            &mut self.export_settings,
            full,
            busy,
            &mut self.export_dialog,
        )
    }

    fn poll_jobs(&mut self) {
        for job in self.jobs.finished() {
            match &job {
                Job::Decoded(..) => self.opening = None,
                Job::Exported(..) => self.exporting = None,
                Job::Auto { .. } => self.auto_running = false,
            }
            match job {
                Job::Decoded(path, Ok((frame, proxy, decode_time))) => match self.engine.load(&frame) {
                    Ok(image) => {
                        let (temp, tint) = as_shot_temp_tint(&frame);
                        self.status = format!(
                            "{} · {}x{} · decoded in {} ms",
                            frame.camera_name(),
                            frame.width,
                            frame.height,
                            decode_time.as_millis()
                        );
                        self.photo = Some(Photo {
                            path,
                            frame: (*frame).into_metadata(),
                            proxy,
                            image: Arc::new(image),
                            state: EditorState::new(temp, tint),
                            decode_time,
                        });
                        self.rendered = None;
                        self.panel.photo_changed();
                    }
                    Err(e) => self.status = format!("Could not load {}: {e}", file_name(&path)),
                },
                Job::Decoded(path, Err(e)) => {
                    self.status = format!("Could not open {}: {e}", file_name(&path))
                }
                Job::Exported(Ok((path, None))) => self.status = format!("Exported {}", path.display()),
                Job::Exported(Ok((path, Some(q)))) => {
                    self.status = format!(
                        "Exported {} (quality lowered to {q} to fit the size limit)",
                        path.display()
                    )
                }
                Job::Exported(Err(e)) => self.status = format!("Export failed: {e}"),
                Job::Auto {
                    path,
                    revision,
                    target,
                    result,
                } => {
                    if let Some(p) = self.photo.as_mut().filter(|p| p.path == path) {
                        p.state.apply_auto(revision, target, result);
                    }
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (open, export, redo, undo, auto_wb, auto) = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut, Modifiers};
            let cmd = Modifiers::COMMAND;
            (
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::O)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::E)),
                // Redo first: egui matches Cmd+Z even when Shift is also held.
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Z)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Z)),
                // Auto white balance first, for the same reason.
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::U)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::U)),
            )
        });
        if auto_wb {
            self.start_auto(AutoTarget::WhiteBalance, ctx);
        } else if auto {
            self.start_auto(AutoTarget::Tone, ctx);
        }
        if open {
            self.pick_and_open(ctx);
        }
        if export && self.photo.is_some() {
            self.export_dialog = true;
        }
        if let Some(p) = &mut self.photo {
            if redo {
                p.state.redo();
            } else if undo {
                p.state.undo();
            }
        }
    }

    /// Start an Auto request on a worker thread, unless one is already running.
    fn start_auto(&mut self, target: AutoTarget, ctx: &egui::Context) {
        let Some(photo) = &self.photo else { return };
        if self.auto_running {
            self.status = "Auto is still working; try again in a moment.".into();
            return;
        }
        self.auto_running = true;
        let (path, revision) = (photo.path.clone(), photo.state.revision());
        let (proxy, frame, recipe) = (
            photo.proxy.clone(),
            photo.frame.clone(),
            photo.state.recipe().clone(),
        );
        self.jobs.spawn(ctx, move || Job::Auto {
            path,
            revision,
            target,
            result: run_auto(target, &proxy, &frame, &recipe),
        });
    }

    fn pick_and_open(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("RAW", &open_dialog_extensions())
            .pick_file()
        {
            self.open(path, ctx);
        }
    }

    fn photo_view(&mut self, ui: &mut egui::Ui) {
        let Some(photo) = &self.photo else {
            ui.centered_and_justified(|ui| ui.label("Open a RAW file (Cmd+O)"));
            return;
        };
        let avail = ui.available_size();
        let size = preview_size(
            (avail.x, avail.y),
            ui.ctx().pixels_per_point(),
            photo.image.display_size(),
        );
        let key = (photo.state.revision(), size);
        if self.rendered != Some(key) {
            let params = DevelopParams::resolve(&photo.frame, photo.state.recipe());
            let started = Instant::now();
            let recreated = self
                .engine
                .render_preview(&photo.image, &params, &mut self.preview, size);
            let timing = self.last_render.clone();
            self.engine.on_work_done(move || {
                *timing.lock().expect("timing lock") = Some(started.elapsed());
            });
            let view = self
                .preview
                .as_ref()
                .expect("rendered")
                .create_view(&Default::default());
            let mut r = self.renderer.write();
            match (recreated, self.preview_id) {
                (false, Some(id)) | (true, Some(id)) => r.update_egui_texture_from_wgpu_texture(
                    &self.engine.device,
                    &view,
                    wgpu::FilterMode::Linear,
                    id,
                ),
                (_, None) => {
                    self.preview_id =
                        Some(r.register_native_texture(&self.engine.device, &view, wgpu::FilterMode::Linear))
                }
            }
            self.rendered = Some(key);
        }
        if let Some(id) = self.preview_id {
            let ppp = ui.ctx().pixels_per_point();
            let points = egui::vec2(size.0 as f32 / ppp, size.1 as f32 / ppp);
            ui.centered_and_justified(|ui| ui.image((id, points)));
        }
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl eframe::App for RawlabApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_jobs();
        self.shortcuts(&ctx);

        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Open...").clicked() {
                    self.pick_and_open(&ctx);
                }
                if ui
                    .add_enabled(self.photo.is_some(), egui::Button::new("Export JPEG..."))
                    .clicked()
                {
                    self.export_dialog = true;
                }
                for b in [&self.opening, &self.exporting].into_iter().flatten() {
                    ui.spinner();
                    ui.label(b);
                }
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(&self.status);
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
        });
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
            self.start_auto(target, &ctx);
        }
        egui::CentralPanel::default().show(ui, |ui| self.photo_view(ui));
        if self.export_dialog && self.show_export_dialog(&ctx) {
            let started = self.export(&ctx);
            self.export_dialog = dialog_stays_open(self.export_dialog, started);
        }
    }
}
