//! The window: a Develop panel on the right, the photo in the middle.
//! All image work goes through `rawlab_gpu::Engine`; this file only wires UI to it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rawlab_core::export::{
    JpegSettings, MEGAPIXELS_RANGE, PERCENTAGE_RANGE, PixelLayout, Resize, export_size,
    lightroom_quality_to_encoder, write_jpeg_with_settings,
};
use rawlab_core::{DevelopParams, RawFrame, as_shot_temp_tint};
use rawlab_gpu::{Engine, GpuImage};

use crate::state::{
    CurveChannel, EditorState, HslChannel, ResizeKind, Slider, add_curve_point, curve_display,
    default_export_path, export_status, export_summary, move_curve_point, nearest_curve_point, preview_size,
    remove_curve_point, set_resize,
};

/// File extensions offered in the Open dialog.
const RAW_FILTER: &[&str] = &[
    "arw", "ARW", "sr2", "srf", "cr2", "cr3", "nef", "raf", "rw2", "orf", "pef", "dng",
];

struct Photo {
    path: PathBuf,
    /// Metadata only: the sensor samples are dropped once the photo is on the GPU.
    frame: RawFrame,
    /// Shared with the export thread, which renders the full-size image off the UI thread.
    image: Arc<GpuImage>,
    state: EditorState,
    decode_time: Duration,
}

enum Job {
    Decoded(PathBuf, Result<(RawFrame, Duration), String>),
    /// The written file, and the encoder quality used when a size limit lowered it.
    Exported(Result<(PathBuf, Option<u8>), String>),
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
    jobs: (std::sync::mpsc::Sender<Job>, Receiver<Job>),
    /// What is running in the background, shown in the toolbar. Opening and exporting are
    /// tracked separately so one finishing does not hide the other.
    opening: Option<String>,
    exporting: Option<String>,
    status: String,
    /// JPEG export settings, kept for the session.
    export_settings: JpegSettings,
    export_dialog: bool,
    /// Develop panel choices that are not part of the recipe.
    panel: PanelState,
}

/// Which tabs are open in the Develop panel, and a curve point being dragged.
struct PanelState {
    curve_channel: CurveChannel,
    hsl_channel: HslChannel,
    curve_drag: Option<usize>,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            curve_channel: CurveChannel::Rgb,
            hsl_channel: HslChannel::Hue,
            curve_drag: None,
        }
    }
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
            jobs: channel(),
            opening: None,
            exporting: None,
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
        let tx = self.jobs.0.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            let result = rawlab_core::decode_file(&path)
                .map(|f| (f, t.elapsed()))
                .map_err(|e| e.to_string());
            let _ = tx.send(Job::Decoded(path, result));
            ctx.request_repaint();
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
        let tx = self.jobs.0.clone();
        let ctx = ctx.clone();
        // The render waits for the GPU and reads back every pixel, so it runs on the worker
        // thread with the JPEG encode. The UI keeps drawing and shows the spinner.
        std::thread::spawn(move || {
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
            let _ = tx.send(Job::Exported(r));
            ctx.request_repaint();
        });
        true
    }

    /// The export settings window. Returns true when the user pressed Export.
    fn export_dialog(&mut self, ctx: &egui::Context) -> bool {
        let Some(photo) = &self.photo else {
            self.export_dialog = false;
            return false;
        };
        let full = photo.image.display_size();
        let busy = self.exporting.is_some();
        let s = &mut self.export_settings;
        let mut open = self.export_dialog;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new("Export JPEG")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.heading("File Settings");
                ui.horizontal(|ui| {
                    ui.label("Quality:");
                    ui.add(egui::Slider::new(&mut s.quality, 0..=100));
                });
                ui.horizontal(|ui| {
                    let mut limit = s.limit_kb.is_some();
                    ui.checkbox(&mut limit, "Limit File Size To:");
                    let mut kb = s.limit_kb.unwrap_or(100);
                    ui.add_enabled(
                        limit,
                        egui::DragValue::new(&mut kb).range(1..=100_000).suffix(" K"),
                    );
                    s.limit_kb = limit.then_some(kb);
                });

                ui.separator();
                ui.heading("Image Sizing");
                ui.horizontal(|ui| {
                    let mut on = s.resize != Resize::None;
                    ui.checkbox(&mut on, "Resize to Fit:");
                    let mut kind = ResizeKind::of(s.resize).unwrap_or(ResizeKind::LongEdge);
                    ui.add_enabled_ui(on, |ui| {
                        egui::ComboBox::from_id_salt("resize kind")
                            .selected_text(kind.label())
                            .show_ui(ui, |ui| {
                                for k in ResizeKind::ALL {
                                    ui.selectable_value(&mut kind, k, k.label());
                                }
                            });
                    });
                    s.resize = set_resize(s.resize, on.then_some(kind));
                });
                ui.horizontal(|ui| {
                    match &mut s.resize {
                        Resize::None => {}
                        Resize::WidthHeight { width, height } => {
                            ui.label("W:");
                            ui.add(px_value(width));
                            ui.label("H:");
                            ui.add(px_value(height));
                        }
                        Resize::Dimensions { long, short } => {
                            ui.add(px_value(long));
                            ui.label("x");
                            ui.add(px_value(short));
                        }
                        Resize::LongEdge(n) | Resize::ShortEdge(n) => {
                            ui.add(px_value(n));
                        }
                        Resize::Megapixels(mp) => {
                            ui.add(
                                egui::DragValue::new(mp)
                                    .range(MEGAPIXELS_RANGE)
                                    .speed(0.1)
                                    .suffix(" MP"),
                            );
                        }
                        Resize::Percentage(p) => {
                            ui.add(egui::DragValue::new(p).range(PERCENTAGE_RANGE).suffix(" %"));
                        }
                    }
                    if s.resize != Resize::None {
                        ui.checkbox(&mut s.dont_enlarge, "Don't Enlarge");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Resolution:");
                    ui.add(
                        egui::DragValue::new(&mut s.ppi)
                            .range(1..=2400)
                            .suffix(" pixels per inch"),
                    );
                });

                ui.separator();
                ui.label(export_summary(s, full));
                ui.horizontal(|ui| {
                    let ready = can_start_export(true, busy);
                    let export = ui
                        .add_enabled(ready, egui::Button::new("Export..."))
                        .on_disabled_hover_text("Wait for the current export to finish");
                    if export.clicked() {
                        go = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        // Pressing Export does not close the window yet: it closes once the export starts.
        self.export_dialog = open && !cancel;
        go
    }

    fn poll_jobs(&mut self) {
        while let Ok(job) = self.jobs.1.try_recv() {
            match &job {
                Job::Decoded(..) => self.opening = None,
                Job::Exported(..) => self.exporting = None,
            }
            match job {
                Job::Decoded(path, Ok((frame, decode_time))) => match self.engine.load(&frame) {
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
                            frame: frame.into_metadata(),
                            image: Arc::new(image),
                            state: EditorState::new(temp, tint),
                            decode_time,
                        });
                        self.rendered = None;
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
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (open, export, redo, undo) = ctx.input_mut(|i| {
            use egui::{Key, KeyboardShortcut, Modifiers};
            let cmd = Modifiers::COMMAND;
            (
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::O)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::E)),
                // Redo first: egui matches Cmd+Z even when Shift is also held.
                i.consume_shortcut(&KeyboardShortcut::new(cmd | Modifiers::SHIFT, Key::Z)),
                i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Z)),
            )
        });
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

    fn pick_and_open(&mut self, ctx: &egui::Context) {
        if let Some(path) = rfd::FileDialog::new().add_filter("RAW", RAW_FILTER).pick_file() {
            self.open(path, ctx);
        }
    }

    fn develop_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Develop");
        ui.add_space(4.0);
        let Some(photo) = &mut self.photo else {
            ui.label("No photo open.");
            return;
        };
        let st = &mut photo.state;

        ui.horizontal(|ui| {
            ui.label("White balance:");
            let label = if st.is_as_shot() { "As Shot" } else { "Custom" };
            if ui.selectable_label(st.is_as_shot(), label).clicked() {
                st.set_as_shot();
            }
        });
        for s in Slider::BASIC {
            if s == Slider::Exposure {
                ui.separator();
                ui.label("Tone");
            }
            slider_row(ui, st, s);
        }
        ui.separator();
        ui.label("Presence");
        let mut about_to_use_guides = false;
        for s in Slider::PRESENCE {
            about_to_use_guides |= slider_row(ui, st, s) && s.needs_guides();
        }
        // Build the Texture, Clarity and Dehaze guides as soon as the pointer reaches one of
        // their sliders, so the first drag does not pay for them. Once per photo.
        if about_to_use_guides {
            self.engine.prepare_guides(&photo.image);
        }

        ui.separator();
        let panel = &mut self.panel;
        egui::CollapsingHeader::new("Tone Curve")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for ch in CurveChannel::ALL {
                        if ui
                            .selectable_label(panel.curve_channel == ch, ch.label())
                            .clicked()
                        {
                            panel.curve_channel = ch;
                            panel.curve_drag = None;
                        }
                    }
                    if ui.small_button("Reset").clicked() {
                        st.reset_curve(panel.curve_channel);
                    }
                });
                curve_editor(ui, st, panel.curve_channel, &mut panel.curve_drag);
                ui.small("Click to add a point, drag to move it, double-click to remove it.");
                ui.label("Region");
                for s in Slider::CURVE_REGIONS {
                    slider_row(ui, st, s);
                }
                egui::CollapsingHeader::new("Split points").show(ui, |ui| {
                    for s in Slider::CURVE_SPLITS {
                        slider_row(ui, st, s);
                    }
                });
            });

        egui::CollapsingHeader::new("Color Mixer")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for ch in HslChannel::ALL {
                        if ui.selectable_label(panel.hsl_channel == ch, ch.label()).clicked() {
                            panel.hsl_channel = ch;
                        }
                    }
                    if ui.small_button("Reset").clicked() {
                        st.reset_hsl();
                    }
                });
                for s in Slider::hsl(panel.hsl_channel) {
                    slider_row(ui, st, s);
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add_enabled(st.can_undo(), egui::Button::new("Undo")).clicked() {
                st.undo();
            }
            if ui.add_enabled(st.can_redo(), egui::Button::new("Redo")).clicked() {
                st.redo();
            }
            if ui.button("Reset all").clicked() {
                st.reset_all();
            }
        });
        ui.add_space(8.0);
        ui.collapsing("Edit recipe (JSON)", |ui| {
            ui.monospace(st.recipe().to_json());
        });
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
            self.engine.queue.on_submitted_work_done(move || {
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

/// Draw one slider. Returns true while the pointer is over it.
fn slider_row(ui: &mut egui::Ui, st: &mut EditorState, s: Slider) -> bool {
    let (lo, hi) = s.range();
    let mut v = st.value(s);
    ui.horizontal(|ui| {
        ui.add_sized([80.0, 18.0], egui::Label::new(s.label()));
        let mut slider = egui::Slider::new(&mut v, lo..=hi).step_by(s.step() as f64);
        if s == Slider::Temperature {
            slider = slider.logarithmic(true).suffix(" K").fixed_decimals(0);
        } else if s == Slider::Exposure {
            slider = slider.fixed_decimals(2);
        } else {
            slider = slider.fixed_decimals(0);
        }
        let resp = ui.add(slider);
        if resp.changed() {
            st.set(s, v, resp.drag_started() || !resp.dragged());
        }
        if resp.double_clicked() {
            st.reset(s);
        }
        resp.hovered()
    })
    .inner
}

fn px_value(v: &mut u32) -> egui::DragValue<'_> {
    egui::DragValue::new(v).range(1..=65_535).suffix(" px")
}

/// Whether the export settings window stays open after Export was pressed. It closes only
/// when the export started; a cancelled save dialog or a size error keeps it, with its settings,
/// so the user can fix and retry.
fn dialog_stays_open(open: bool, export_started: bool) -> bool {
    open && !export_started
}

/// An export can start when a photo is open and no other export is still running. Two at
/// once would race on the toolbar status and could both write the same file.
fn can_start_export(photo_open: bool, exporting: bool) -> bool {
    photo_open && !exporting
}

/// Whether a curve drag's move starts a new undo step: only the first move of a drag on an
/// existing point. A drag that began by adding a point already started its step.
fn drag_move_begins_edit(drag_started: bool, point_added: bool) -> bool {
    drag_started && !point_added
}

/// The point curve editor: a square plot of the curve, with draggable points.
/// Point logic lives in `state` (add, move, remove, hit test); this only maps the mouse.
fn curve_editor(ui: &mut egui::Ui, st: &mut EditorState, ch: CurveChannel, drag: &mut Option<usize>) {
    let side = ui.available_width().clamp(120.0, 280.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click_and_drag());
    let to_screen = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + x / 255.0 * rect.width(),
            rect.bottom() - y / 255.0 * rect.height(),
        )
    };
    let from_screen = |p: egui::Pos2| {
        (
            (p.x - rect.left()) / rect.width() * 255.0,
            (rect.bottom() - p.y) / rect.height() * 255.0,
        )
    };
    let hit_radius = 8.0 / rect.width() * 255.0;

    let press = ui.input(|i| i.pointer.press_origin());
    let mut added = false;
    if resp.drag_started()
        && let Some(pos) = press
    {
        let (x, y) = from_screen(pos);
        let pts = st.curve_points(ch);
        *drag = match nearest_curve_point(pts, x, y, hit_radius) {
            Some(i) => Some(i),
            None => {
                let (v, i) = add_curve_point(pts, x, y);
                st.set_curve_points(ch, v, true);
                added = true;
                Some(i)
            }
        };
    }
    if resp.dragged()
        && let (Some(i), Some(pos)) = (*drag, resp.interact_pointer_pos())
    {
        let (x, y) = from_screen(pos);
        let v = move_curve_point(st.curve_points(ch), i, x, y);
        st.set_curve_points(ch, v, drag_move_begins_edit(resp.drag_started(), added));
    }
    if resp.drag_stopped() {
        *drag = None;
    }
    if let Some(pos) = resp.interact_pointer_pos() {
        let (x, y) = from_screen(pos);
        let hit = nearest_curve_point(st.curve_points(ch), x, y, hit_radius);
        if resp.double_clicked() {
            if let Some(i) = hit {
                let v = remove_curve_point(st.curve_points(ch), i);
                st.set_curve_points(ch, v, true);
            }
        } else if resp.clicked() && hit.is_none() {
            let (v, _) = add_curve_point(st.curve_points(ch), x, y);
            st.set_curve_points(ch, v, true);
        }
    }

    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, 2.0, visuals.extreme_bg_color);
    let grid = egui::Stroke::new(1.0, visuals.faint_bg_color.gamma_multiply(3.0));
    for i in 1..4 {
        let t = i as f32 * 255.0 / 4.0;
        painter.line_segment([to_screen(t, 0.0), to_screen(t, 255.0)], grid);
        painter.line_segment([to_screen(0.0, t), to_screen(255.0, t)], grid);
    }
    painter.line_segment([to_screen(0.0, 0.0), to_screen(255.0, 255.0)], grid);
    let color = match ch {
        CurveChannel::Rgb => visuals.strong_text_color(),
        CurveChannel::Red => egui::Color32::from_rgb(230, 80, 80),
        CurveChannel::Green => egui::Color32::from_rgb(90, 200, 90),
        CurveChannel::Blue => egui::Color32::from_rgb(90, 140, 240),
    };
    let line: Vec<egui::Pos2> = curve_display(&st.recipe().tone_curve, ch)
        .iter()
        .enumerate()
        .map(|(i, v)| to_screen(i as f32, *v))
        .collect();
    painter.add(egui::Shape::line(line, egui::Stroke::new(1.5, color)));
    for (i, p) in st.curve_points(ch).iter().enumerate() {
        let active = *drag == Some(i);
        painter.circle(
            to_screen(p.x, p.y),
            if active { 5.0 } else { 4.0 },
            if active { color } else { visuals.extreme_bg_color },
            egui::Stroke::new(1.5, color),
        );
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
        egui::Panel::right("develop")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.develop_panel(ui));
            });
        egui::CentralPanel::default().show(ui, |ui| self.photo_view(ui));
        if self.export_dialog && self.export_dialog(&ctx) {
            let started = self.export(&ctx);
            self.export_dialog = dialog_stays_open(self.export_dialog, started);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::CurveChannel;

    #[test]
    fn export_window_closes_only_when_the_export_starts() {
        assert!(!dialog_stays_open(true, true), "started: close");
        assert!(
            dialog_stays_open(true, false),
            "save dialog cancelled or size error: stay"
        );
        assert!(!dialog_stays_open(false, false), "already closed stays closed");
    }

    #[test]
    fn second_export_waits_for_the_first() {
        assert!(can_start_export(true, false));
        assert!(!can_start_export(true, true), "a running export blocks another");
        assert!(
            !can_start_export(false, false),
            "nothing to export without a photo"
        );
    }

    /// Replays the editor's calls for one drag and counts the undo steps it made.
    fn undo_steps_for_drag(start_on_point: bool) -> usize {
        let ch = CurveChannel::Rgb;
        let mut st = EditorState::new(5500.0, 0.0);
        let (v, i) = add_curve_point(st.curve_points(ch), 100.0, 100.0);
        let added = !start_on_point;
        if start_on_point {
            // The point already exists before the gesture: no history yet.
            let mut r = st.recipe().clone();
            r.tone_curve.point = v;
            st = st.with_recipe_for_test(r);
        } else {
            st.set_curve_points(ch, v, true);
        }
        for (n, y) in [110.0, 120.0, 130.0].into_iter().enumerate() {
            let v = move_curve_point(st.curve_points(ch), i, 100.0, y);
            st.set_curve_points(ch, v, drag_move_begins_edit(n == 0, added));
        }
        let mut steps = 0;
        while st.can_undo() {
            st.undo();
            steps += 1;
        }
        steps
    }

    #[test]
    fn one_curve_drag_is_one_undo_step() {
        assert_eq!(undo_steps_for_drag(false), 1, "drag that adds a point");
        assert_eq!(undo_steps_for_drag(true), 1, "drag on an existing point");
    }
}
