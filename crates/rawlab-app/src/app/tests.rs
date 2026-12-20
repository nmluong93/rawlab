//! Whole-app UI tests: the real [`RawlabApp`] runs headless on a GPU through `egui_kittest`,
//! with a throwaway library. They click and type as a user would and check what the window
//! shows, including the rendered photo. Skipped (with a note) when no GPU adapter exists.

use std::path::PathBuf;
use std::time::Duration;

use egui::accesskit::Role;
use egui_kittest::kittest::Queryable as _;
use egui_kittest::wgpu::{WgpuTestRenderer, default_wgpu_setup};
use egui_kittest::{Harness, HarnessBuilder};
use rawlab_core::EditRecipe;
use rawlab_core::synthetic::flat_frame;

use super::RawlabApp;
use crate::jobs::OpenRequest;
use crate::state::Module;

/// A folder for a library that is unique to the test and removed when the test ends.
pub(super) struct TempCatalog(PathBuf);

impl TempCatalog {
    pub(super) fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rawlab-ui-{}-{test}", std::process::id()));
        Self(dir)
    }
}

impl Drop for TempCatalog {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A GPU renderer of its own for one test, or `None` (test skipped) without an adapter.
fn gpu_renderer() -> Option<WgpuTestRenderer> {
    let mut setup = default_wgpu_setup();
    // No Vulkan debug names. Debug builds turn them on, and the Vulkan loader on Linux CI
    // (1.3.275) crashes in vkSetDebugUtilsObjectNameEXT while another test's instance is
    // created or destroyed: plain `cargo test` runs these tests in one process, each with an
    // instance of its own, and crashed in about half the runs.
    if let egui_wgpu::WgpuSetup::CreateNew(new) = &mut setup {
        new.instance_descriptor.flags.remove(wgpu::InstanceFlags::DEBUG);
    }
    let instance = pollster::block_on(setup.new_instance());
    let state = pollster::block_on(egui_wgpu::RenderState::create(
        &egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        },
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ));
    match state {
        Ok(state) => Some(WgpuTestRenderer::from_render_state(state)),
        Err(e) => {
            eprintln!("skipping app UI test, no GPU: {e}");
            None
        }
    }
}

/// The app harness of one test. When the test ends it waits for the app's background jobs
/// before the app (and its GPU device) goes: a job still rendering when the test process exits
/// can crash Mesa's software driver after every test passed.
pub(super) struct AppHarness(Harness<'static, RawlabApp>);

impl std::ops::Deref for AppHarness {
    type Target = Harness<'static, RawlabApp>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for AppHarness {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Drop for AppHarness {
    fn drop(&mut self) {
        let idle = self.0.state().jobs.wait_idle(Duration::from_secs(60));
        if !idle && !std::thread::panicking() {
            panic!("background jobs still running a minute after the test ended");
        }
    }
}

/// The whole app in a 1200x800 window, or `None` without a GPU.
pub(super) fn app(catalog: &TempCatalog) -> Option<AppHarness> {
    let renderer = gpu_renderer()?;
    let path = catalog.0.clone();
    // An edit schedules an autosave half a second later (two steps at kittest's quarter-second
    // step), and the save's job wakes the UI again from another thread whenever it finishes.
    // kittest's default of 4 steps (1 s) is too tight for that chain and fails at random, so
    // allow 3 s.
    let mut h = HarnessBuilder::default()
        .with_size([1200.0, 800.0])
        .with_max_steps(12)
        .renderer(renderer)
        .build_eframe(move |cc| RawlabApp::with_library(cc, None, Some(path)).expect("app starts"));
    h.run();
    Some(AppHarness(h))
}

/// Hand the app a decoded synthetic photo, as the decode job does after File > Open.
fn open_gray_photo(h: &mut Harness<'_, RawlabApp>) {
    open_frame(h, flat_frame(240, 160, [0.18, 0.18, 0.18]));
}

/// Open `frame` as the photo `synthetic.ARW`, outside the catalog.
pub(super) fn open_frame(h: &mut Harness<'_, RawlabApp>, frame: rawlab_core::RawFrame) {
    let request = OpenRequest {
        path: PathBuf::from("synthetic.ARW"),
        id: None,
        recipe: EditRecipe::default(),
        history: None,
    };
    let proxy = std::sync::Arc::new(rawlab_core::AnalysisProxy::from_frame(&frame));
    let ctx = h.ctx.clone();
    h.state_mut().photo_decoded(
        Box::new(request),
        Ok((Box::new(frame), proxy, Duration::ZERO)),
        &ctx,
    );
    h.run();
    let steps = h.state().photo.as_ref().map(|p| p.state.history().steps().len());
    assert_eq!(steps, Some(1), "opening a photo must not record edits");
}

/// Mean brightness (0..255) of the middle of the photo preview as it appears on screen.
fn preview_brightness(h: &mut Harness<'_, RawlabApp>) -> f32 {
    let rect = h.get_by_label("Photo preview").rect();
    let ppp = h.ctx.pixels_per_point();
    let image = h.render().expect("render the window");
    let c = rect.center();
    let (cx, cy) = ((c.x * ppp) as i64, (c.y * ppp) as i64);
    let mut sum = 0.0;
    let mut n = 0.0;
    for y in cy - 10..cy + 10 {
        for x in cx - 10..cx + 10 {
            let p = image.get_pixel(x as u32, y as u32).0;
            sum += (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0;
            n += 1.0;
        }
    }
    sum / n
}

fn exposure(h: &Harness<'_, RawlabApp>) -> f32 {
    h.state()
        .photo
        .as_ref()
        .expect("photo open")
        .state
        .recipe()
        .exposure
}

#[test]
fn starts_in_an_empty_library() {
    let catalog = TempCatalog::new("empty-library");
    let Some(h) = app(&catalog) else { return };
    assert_eq!(h.state().module, Module::Library);
    assert!(h.state().catalog.is_some(), "the test library opened");
    let folder = h.state().library_folder.clone().expect("a library folder");
    assert!(
        folder.starts_with(catalog.0.canonicalize().unwrap()),
        "inside the test folder"
    );
    assert!(
        h.state().settings_path.is_none(),
        "this computer's settings are left alone"
    );
    h.get_by_label_contains("Import photos to start (Cmd+Shift+I).");
    assert!(h.state().photo.is_none());
}

fn gray_request(name: &str) -> OpenRequest {
    OpenRequest {
        path: PathBuf::from(name),
        id: None,
        recipe: EditRecipe::default(),
        history: None,
    }
}

fn gray_decoded() -> crate::jobs::Decoded {
    let frame = flat_frame(240, 160, [0.18, 0.18, 0.18]);
    let proxy = std::sync::Arc::new(rawlab_core::AnalysisProxy::from_frame(&frame));
    (Box::new(frame), proxy, Duration::ZERO)
}

#[test]
fn a_photo_decoded_ahead_opens_at_once() {
    let catalog = TempCatalog::new("prefetched-open");
    let Some(mut h) = app(&catalog) else { return };
    let ctx = h.ctx.clone();
    let path = PathBuf::from("next.ARW");
    let app = h.state_mut();
    assert_eq!(app.prefetch.want([path.clone()]), vec![path.clone()]);
    app.prefetched(path.clone(), Ok(gray_decoded()), &ctx);
    // Opening it needs no decode job: the photo is in Develop in the same call.
    app.open(gray_request("next.ARW"), &ctx);
    assert!(app.opening.is_none());
    assert_eq!(app.photo.as_ref().map(|p| p.path.clone()), Some(path.clone()));
    assert_eq!(app.module, Module::Develop);
    // It was handed over, not kept twice.
    assert!(app.prefetch.take(&path).is_none());
    h.run();
    h.get_by_label("Photo preview");
}

#[test]
fn a_photo_asked_for_while_decoding_ahead_opens_when_that_finishes() {
    let catalog = TempCatalog::new("prefetch-wait");
    let Some(mut h) = app(&catalog) else { return };
    let ctx = h.ctx.clone();
    let path = PathBuf::from("next.ARW");
    let app = h.state_mut();
    app.prefetch.want([path.clone()]);
    app.open(gray_request("next.ARW"), &ctx);
    // Not decoded twice: it waits for the running decode.
    assert!(app.photo.is_none() && app.opening.is_some());
    app.prefetched(path.clone(), Ok(gray_decoded()), &ctx);
    assert!(app.opening.is_none());
    assert_eq!(app.photo.as_ref().map(|p| p.path.clone()), Some(path));
}

#[test]
fn a_newer_open_replaces_one_waiting_for_its_prefetch() {
    let catalog = TempCatalog::new("prefetch-replaced");
    let Some(mut h) = app(&catalog) else { return };
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    app.prefetch
        .want([PathBuf::from("a.ARW"), PathBuf::from("b.ARW")]);
    app.open(gray_request("a.ARW"), &ctx);
    app.open(gray_request("b.ARW"), &ctx);
    // a finishing first does not open it: b was asked for last. a is kept for later.
    app.prefetched(PathBuf::from("a.ARW"), Ok(gray_decoded()), &ctx);
    assert!(app.photo.is_none());
    app.prefetched(PathBuf::from("b.ARW"), Ok(gray_decoded()), &ctx);
    assert_eq!(
        app.photo.as_ref().map(|p| p.path.clone()),
        Some(PathBuf::from("b.ARW"))
    );
}

#[test]
fn a_slow_decode_does_not_replace_the_photo_moved_on_to() {
    let catalog = TempCatalog::new("stale-decode");
    let Some(mut h) = app(&catalog) else { return };
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    // A is not decoded ahead: a decode starts for it.
    app.open(gray_request("a.ARW"), &ctx);
    let a_request = app.open_requests;
    // Meanwhile the user steps to B, which was decoded ahead and opens at once.
    app.prefetch.want([PathBuf::from("b.ARW")]);
    app.prefetched(PathBuf::from("b.ARW"), Ok(gray_decoded()), &ctx);
    app.open(gray_request("b.ARW"), &ctx);
    // A's decode arrives late and is dropped.
    app.decode_finished(
        a_request,
        Box::new(gray_request("a.ARW")),
        Ok(gray_decoded()),
        &ctx,
    );
    assert_eq!(
        app.photo.as_ref().map(|p| p.path.clone()),
        Some(PathBuf::from("b.ARW"))
    );
    // The latest request's own decode is shown.
    app.open(gray_request("c.ARW"), &ctx);
    let c_request = app.open_requests;
    app.decode_finished(
        c_request,
        Box::new(gray_request("c.ARW")),
        Ok(gray_decoded()),
        &ctx,
    );
    assert_eq!(
        app.photo.as_ref().map(|p| p.path.clone()),
        Some(PathBuf::from("c.ARW"))
    );
    assert!(app.opening.is_none());
}

#[test]
fn changing_the_process_version_rebuilds_the_base_image_with_its_demosaic() {
    use rawlab_core::develop::Demosaic;
    let catalog = TempCatalog::new("reload-demosaic");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    let photo = app.photo.as_mut().unwrap();
    assert!(photo.demosaic_current());
    let generation = photo.generation;
    // Moving the recipe back to process version 3 asks for the bilinear demosaic.
    let mut old = photo.state.recipe().clone();
    old.process_version = 3;
    photo.state.apply_recipe(old, "Old version");
    assert!(!app.photo.as_ref().unwrap().demosaic_current());
    app.reload_if_demosaic_changed(&ctx);
    assert_eq!(app.reloading, Some((generation, Demosaic::Bilinear)));
    let frame = flat_frame(240, 160, [0.18, 0.18, 0.18]);
    let rebuilt = std::sync::Arc::new(app.engine.load(&frame, Demosaic::Bilinear).unwrap());
    // A rebuild for a photo no longer open is dropped.
    app.reloaded(generation + 1, Demosaic::Bilinear, Ok(rebuilt.clone()));
    assert!(!app.photo.as_ref().unwrap().demosaic_current());
    // The open photo's rebuild replaces its base image and asks for a new frame.
    app.reloaded(generation, Demosaic::Bilinear, Ok(rebuilt));
    assert!(app.photo.as_ref().unwrap().demosaic_current());
    assert!(app.rendered.is_none());
    assert_eq!(app.reloading, None);
    app.reload_if_demosaic_changed(&ctx);
    assert_eq!(app.reloading, None);
}

#[test]
fn a_failed_base_image_rebuild_is_not_retried_every_frame() {
    use rawlab_core::develop::Demosaic;
    let catalog = TempCatalog::new("reload-failed");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    let photo = app.photo.as_mut().unwrap();
    let generation = photo.generation;
    let mut old = photo.state.recipe().clone();
    old.process_version = 3;
    photo.state.apply_recipe(old, "Old version");
    // The photo has no file on disk, so its rebuild fails.
    app.reload_if_demosaic_changed(&ctx);
    let failed = wait_for_reload(app);
    assert!(failed.is_err());
    app.reloaded(generation, Demosaic::Bilinear, failed);
    assert!(app.status.contains("Could not reload"), "{}", app.status);
    // Later frames must not decode the photo again.
    app.reload_if_demosaic_changed(&ctx);
    assert_eq!(app.reloading, Some((generation, Demosaic::Bilinear)));
    std::thread::sleep(Duration::from_millis(300));
    let again = app
        .jobs
        .finished()
        .filter(|j| matches!(j, crate::jobs::Job::Reloaded(..)))
        .count();
    assert_eq!(again, 0, "a failed rebuild was started again");
}

/// The result of the rebuild job started last, waiting up to a few seconds for it.
fn wait_for_reload(app: &mut RawlabApp) -> Result<std::sync::Arc<rawlab_gpu::GpuImage>, String> {
    for _ in 0..200 {
        for job in app.jobs.finished() {
            if let crate::jobs::Job::Reloaded(_, _, result) = job {
                return result;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the rebuild job did not finish");
}

#[test]
fn the_library_thumbnail_stands_in_while_a_photo_decodes() {
    let catalog = TempCatalog::new("loading-thumb");
    let Some(mut h) = app(&catalog) else { return };
    let ctx = h.ctx.clone();
    let id = rawlab_core::PhotoId(7);
    let texture = ctx.load_texture(
        "thumb",
        egui::ColorImage::filled([32, 21], egui::Color32::GRAY),
        Default::default(),
    );
    let app = h.state_mut();
    for load in app.thumbs.start_loading(&[id]) {
        app.thumbs.finish(load, Some(texture.clone()));
    }
    app.module = Module::Develop;
    app.opening = Some("Opening next.ARW...".into());
    app.opening_id = Some(id);
    // The status bar spins while opening, so step a few frames instead of settling.
    h.run_steps(3);
    h.get_by_label("Photo loading");
    // Once the photo arrives, the real preview replaces it.
    let app = h.state_mut();
    app.opening = None;
    app.photo_decoded(Box::new(gray_request("next.ARW")), Ok(gray_decoded()), &ctx);
    h.run();
    assert!(h.query_by_label("Photo loading").is_none());
    h.get_by_label("Photo preview");
}

#[test]
fn opening_a_photo_shows_it_in_develop() {
    let catalog = TempCatalog::new("open-photo");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    assert_eq!(h.state().module, Module::Develop);
    h.get_by_label("Photo preview");
    let gray = preview_brightness(&mut h);
    assert!(gray > 10.0 && gray < 245.0, "a mid-gray photo, got {gray}");
}

#[test]
fn exposure_slider_brightens_the_preview_and_cmd_z_undoes_it() {
    let catalog = TempCatalog::new("exposure-undo");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    let before = preview_brightness(&mut h);

    h.get_by_role_and_label(Role::Slider, "Exposure")
        .set_value_accesskit(1.5);
    h.run();
    assert_eq!(exposure(&h), 1.5);
    let brighter = preview_brightness(&mut h);
    assert!(brighter > before + 20.0, "+1.5 EV: {before} -> {brighter}");

    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(exposure(&h), 0.0);
    let back = preview_brightness(&mut h);
    assert!(
        (back - before).abs() < 2.0,
        "undo restores the look: {before} vs {back}"
    );
}

#[test]
fn export_button_opens_the_dialog_and_cancel_closes_it() {
    let catalog = TempCatalog::new("export-dialog");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    h.get_by_label("Export...").click();
    h.run();
    assert!(h.state().export_dialog);
    h.get_by_label("Cancel").click();
    h.run();
    assert!(!h.state().export_dialog);
    assert!(h.query_by_label("File Settings").is_none());
}

#[test]
fn a_custom_export_key_opens_the_dialog_and_the_old_one_does_not() {
    use crate::state::{Command, KeyCombo};
    let catalog = TempCatalog::new("custom-export-key");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    let custom = KeyCombo::new(true, false, egui::Key::K);
    h.state_mut()
        .settings
        .shortcuts
        .set(Command::Export, custom)
        .unwrap();
    let old = Command::Export.default_combo();
    h.key_press_modifiers(old.modifiers(), old.key);
    h.run();
    assert!(!h.state().export_dialog, "the old key no longer exports");
    h.key_press_modifiers(custom.modifiers(), custom.key);
    h.run();
    assert!(h.state().export_dialog);
}

#[test]
fn a_key_pressed_for_the_shortcut_editor_reaches_nothing_else() {
    use crate::state::Command;
    let catalog = TempCatalog::new("capture-key");
    let Some(mut h) = app(&catalog) else { return };
    let app = h.state_mut();
    app.library.set_photos(listed_photos(3), |_| true);
    app.library.select(Some(rawlab_core::PhotoId(1)));
    h.key_press(egui::Key::E);
    h.run_steps(2);
    assert!(h.state().loupe.open);
    let app = h.state_mut();
    app.show_shortcuts = true;
    app.shortcut_editor.start(Command::Export);
    // Esc would leave the loupe; here it only cancels the key change.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().loupe.open, "the loupe did not see Esc");
    assert_eq!(h.state().shortcut_editor.capturing, None);
    // A new key goes to the editor, not to the grid's Cmd+A.
    h.state_mut().shortcut_editor.start(Command::Export);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run();
    assert_eq!(
        h.state().settings.shortcuts.combo(Command::Export),
        crate::state::KeyCombo::new(true, false, egui::Key::K)
    );
}

#[test]
fn tab_hides_the_side_panels_and_shift_tab_every_panel() {
    let catalog = TempCatalog::new("hide-panels");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    assert!(h.query_all_by_label("Exposure").next().is_some());
    h.key_press(egui::Key::Tab);
    h.run();
    let panels = h.state().settings.panels;
    assert!(!panels.left && !panels.right && panels.filmstrip);
    assert!(
        h.query_all_by_label("Exposure").next().is_none(),
        "the adjustments are hidden"
    );
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.query_all_by_label("Exposure").next().is_some());
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
    h.run();
    assert!(!h.state().settings.panels.filmstrip);
    assert!(h.query_all_by_label("Exposure").next().is_none());
}

#[test]
fn tab_hides_the_library_panels_and_shift_tab_the_loupe_filmstrip() {
    let catalog = TempCatalog::new("hide-library-panels");
    let Some(mut h) = app(&catalog) else { return };
    let app = h.state_mut();
    app.library.set_photos(listed_photos(3), |_| true);
    app.library.select(Some(rawlab_core::PhotoId(1)));
    h.run();
    assert!(h.query_all_by_label("Collections").next().is_some());
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(
        h.query_all_by_label("Collections").next().is_none(),
        "Collections is hidden"
    );
    h.key_press(egui::Key::Tab);
    h.run();
    assert!(h.query_all_by_label("Collections").next().is_some());
    // The loupe's filmstrip goes with Shift+Tab.
    h.key_press(egui::Key::E);
    h.run_steps(2);
    assert!(h.state().loupe.open);
    let strip = |h: &AppHarness| h.query_all_by_label("3.ARW").count();
    assert!(strip(&h) > 0, "the filmstrip shows");
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Tab);
    h.run();
    assert_eq!(strip(&h), 0, "the filmstrip is hidden");
}

#[test]
fn library_button_returns_to_the_grid() {
    let catalog = TempCatalog::new("back-to-library");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    h.get_by_label("Library").click();
    h.run();
    assert_eq!(h.state().module, Module::Library);
    h.get_by_label("Develop").click();
    h.run();
    assert_eq!(h.state().module, Module::Develop);
}

#[test]
fn a_library_taken_over_elsewhere_is_let_go() {
    let catalog = TempCatalog::new("taken-over");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    let folder = h.state().library_folder.clone().expect("a library is open");
    let released = h.state().lock.released.clone();
    assert!(
        h.state().lock.heartbeat,
        "the lock heartbeat runs on its own thread"
    );
    let owner = rawlab_core::catalog::LockOwner {
        host: "Studio".into(),
        pid: 1,
        since: 0,
        heartbeat: 0,
    };
    h.state_mut().lock_refreshed(
        folder.clone(),
        Err(rawlab_core::catalog::LockError::Held(owner.clone())),
    );
    h.run();
    let app = h.state();
    assert!(app.catalog.is_none() && app.photo.is_none() && app.library_folder.is_none());
    assert_eq!(app.module, Module::Library);
    assert_eq!(app.gate, Some(crate::state::Gate::Locked(folder, owner)));
    assert!(
        app.status.starts_with("Studio opened this library"),
        "{}",
        app.status
    );
    assert!(
        released.load(std::sync::atomic::Ordering::SeqCst),
        "workers are told to stop"
    );
    h.get_by_label("Library in use");
}

#[test]
fn an_imported_dcp_profile_is_listed_for_its_camera_and_renders() {
    use rawlab_core::Profile;
    let catalog = TempCatalog::new("import-profile");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    let src_dir = catalog.0.join("downloads");
    std::fs::create_dir_all(&src_dir).unwrap();
    // The synthetic photo's camera is "Synthetic 240x160".
    let mine = src_dir.join("mine.dcp");
    let other = src_dir.join("other.dcp");
    std::fs::write(
        &mine,
        rawlab_core::synthetic::profile_dcp("Plain", "Synthetic 240x160"),
    )
    .unwrap();
    std::fs::write(
        &other,
        rawlab_core::synthetic::profile_dcp("Other", "Sony ILCE-7M2"),
    )
    .unwrap();
    let app = h.state_mut();
    let dir = app
        .library_folder
        .clone()
        .unwrap()
        .join(rawlab_core::camera_profile::PROFILES_DIR);
    app.import_camera_profile_from(&mine, &dir);
    app.import_camera_profile_from(&other, &dir);
    assert!(app.status.contains("does not list it"), "{}", app.status);
    let photo = app.photo.as_mut().unwrap();
    let names: Vec<_> = photo
        .frame
        .camera_profiles
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(names, ["Plain"]);
    // Standard has a lookup table; this DCP has none, so picking it changes the render.
    assert!(photo.params().profile.table.is_some());
    photo.state.set_profile(Profile::Dcp { name: "Plain".into() });
    assert!(photo.params().profile.table.is_none());
    assert!(dir.join("mine.dcp").is_file() && dir.join("other.dcp").is_file());
}

/// Catalog photos 1..=n for the Library list, with originals that do not exist.
fn listed_photos(n: i64) -> Vec<rawlab_core::CatalogPhoto> {
    (1..=n)
        .map(|i| rawlab_core::CatalogPhoto {
            id: rawlab_core::PhotoId(i),
            path: PathBuf::from(format!("/rawlab-test-missing/{i}.ARW")),
            file_name: format!("{i}.ARW"),
            camera: None,
            lens: None,
            captured: None,
            edited: false,
            has_thumbnail: false,
            rating: 0,
            flag: rawlab_core::Flag::Unflagged,
            label: rawlab_core::ColorLabel::None,
            keywords: Vec::new(),
            collections: Vec::new(),
            copy: None,
        })
        .collect()
}

#[test]
fn the_loupe_shows_the_selected_photo_large_and_culls_with_the_keyboard() {
    let catalog = TempCatalog::new("loupe");
    let Some(mut h) = app(&catalog) else { return };
    let ctx = h.ctx.clone();
    let (first, second) = (rawlab_core::PhotoId(1), rawlab_core::PhotoId(2));
    let app = h.state_mut();
    app.library.set_photos(listed_photos(3), |_| true);
    app.library.select(Some(first));
    // E opens the loupe on the selection, which asks for that photo.
    h.key_press(egui::Key::E);
    h.run_steps(2);
    let app = h.state_mut();
    assert!(app.loupe.open && app.module == Module::Library);
    assert!(app.loupe.wants(Some(first)));
    // The photo it asked for arrives: it stays in the Library, shown large.
    let request = OpenRequest {
        id: Some(first),
        ..gray_request("1.ARW")
    };
    app.opening = None;
    app.photo_decoded(Box::new(request), Ok(gray_decoded()), &ctx);
    h.run();
    assert_eq!(h.state().module, Module::Library);
    h.get_by_label("Photo preview");
    assert!(h.query_by_label("Auto advance").is_some());
    // Shift+P picks it and moves on to the next photo.
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::P);
    h.run_steps(2);
    let app = h.state();
    assert_eq!(
        app.library.photo(first).map(|p| p.flag),
        Some(rawlab_core::Flag::Pick)
    );
    assert_eq!(app.library.selected(), Some(second));
    // Its original is missing, so the loupe says it cannot show it, without retrying.
    assert!(app.status.contains("missing"), "{}", app.status);
    h.get_by_label_contains("cannot be shown");
    // Left goes back; the open photo shows again. Enter opens it in Develop.
    h.key_press(egui::Key::ArrowLeft);
    h.run();
    assert_eq!(h.state().library.selected(), Some(first));
    h.get_by_label("Photo preview");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().module, Module::Develop);
    // E from Develop comes back to the loupe, and Esc to the grid.
    h.key_press(egui::Key::E);
    h.run();
    assert!(h.state().loupe.open && h.state().module == Module::Library);
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().loupe.open);
}

#[test]
fn auto_advance_moves_on_after_a_rating() {
    let catalog = TempCatalog::new("auto-advance");
    let Some(mut h) = app(&catalog) else { return };
    let app = h.state_mut();
    app.library.set_photos(listed_photos(2), |_| true);
    app.library.select(Some(rawlab_core::PhotoId(1)));
    h.key_press(egui::Key::Num3);
    h.run();
    assert_eq!(
        h.state().library.selected(),
        Some(rawlab_core::PhotoId(1)),
        "off by default"
    );
    h.state_mut().loupe.auto_advance = true;
    h.key_press(egui::Key::Num4);
    h.run();
    let app = h.state();
    assert_eq!(
        app.library.photo(rawlab_core::PhotoId(1)).map(|p| p.rating),
        Some(4)
    );
    assert_eq!(app.library.selected(), Some(rawlab_core::PhotoId(2)));
    // At the end there is nowhere to go.
    h.key_press(egui::Key::Num2);
    h.run();
    assert_eq!(h.state().library.selected(), Some(rawlab_core::PhotoId(2)));
}

#[test]
fn label_keys_label_the_selection_and_the_same_key_clears_it() {
    use rawlab_core::{ColorLabel, PhotoId};
    let catalog = TempCatalog::new("label-keys");
    let Some(mut h) = app(&catalog) else { return };
    let app = h.state_mut();
    app.library.set_photos(listed_photos(2), |_| true);
    app.library.select(Some(PhotoId(1)));
    let label = |h: &Harness<'_, RawlabApp>, id| h.state().library.photo(id).map(|p| p.label);
    h.key_press(egui::Key::Num6);
    h.run();
    assert_eq!(label(&h, PhotoId(1)), Some(ColorLabel::Red));
    assert!(h.state().status.contains("Labeled red"), "{}", h.state().status);
    // Another color replaces it; the same key again clears it.
    h.key_press(egui::Key::Num8);
    h.run();
    assert_eq!(label(&h, PhotoId(1)), Some(ColorLabel::Green));
    h.key_press(egui::Key::Num8);
    h.run();
    assert_eq!(label(&h, PhotoId(1)), Some(ColorLabel::None));
    assert_eq!(label(&h, PhotoId(2)), Some(ColorLabel::None));
}

#[test]
fn compare_shows_two_photos_with_their_edits_and_steps_the_candidate() {
    use rawlab_core::PhotoId;
    let catalog = TempCatalog::new("compare");
    let Some(mut h) = app(&catalog) else { return };
    let ctx = h.ctx.clone();
    let app = h.state_mut();
    app.library.set_photos(listed_photos(3), |_| true);
    // Photo 1 is open in Develop, so it renders from the GPU; 2 and 3 have no original.
    let request = OpenRequest {
        id: Some(PhotoId(1)),
        ..gray_request("1.ARW")
    };
    app.photo_decoded(Box::new(request), Ok(gray_decoded()), &ctx);
    h.run();
    h.key_press(egui::Key::G);
    h.run();
    h.state_mut().library.select(Some(PhotoId(1)));
    h.key_press(egui::Key::C);
    h.run();
    let app = h.state();
    assert!(app.compare.open && app.module == Module::Library);
    assert_eq!(app.compare.pair(), vec![PhotoId(1), PhotoId(2)]);
    assert_eq!(
        app.library.selected(),
        Some(PhotoId(2)),
        "the candidate is active"
    );
    h.get_by_label("Select photo");
    h.get_by_label("Candidate photo");
    // The open photo's render arrives; the missing one says it cannot be shown.
    let mut rendered = false;
    for _ in 0..250 {
        h.run();
        let app = h.state_mut();
        if app.compare_renders.get(PhotoId(1)).is_some() && app.compare_renders.failed(PhotoId(2)) {
            rendered = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(rendered, "the compare renders did not finish");
    h.run();
    h.get_by_label_contains("cannot be shown");
    // Right: the next candidate. Up swaps. A rating goes to the active photo.
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert_eq!(h.state().compare.pair(), vec![PhotoId(1), PhotoId(3)]);
    h.key_press(egui::Key::ArrowUp);
    h.run();
    assert_eq!(h.state().compare.pair(), vec![PhotoId(3), PhotoId(1)]);
    h.key_press(egui::Key::Num2);
    h.run();
    assert_eq!(h.state().library.photo(PhotoId(3)).map(|p| p.rating), Some(2));
    // C again: back to the grid, renders dropped.
    h.key_press(egui::Key::C);
    h.run();
    let app = h.state_mut();
    assert!(!app.compare.open);
    assert!(app.compare_renders.get(PhotoId(1)).is_none());
}

#[test]
fn spot_removal_places_resizes_and_deletes_spots_on_the_photo() {
    let catalog = TempCatalog::new("spots");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    h.key_press(egui::Key::Q);
    h.run();
    assert!(h.state().panel.spots.active);
    let spots = |h: &Harness<'_, RawlabApp>| {
        h.state()
            .photo
            .as_ref()
            .map(|p| p.state.recipe().spots.clone())
            .unwrap()
    };
    // A click on the photo places a spot there, with a source beside it.
    h.get_by_label("Photo preview").click();
    h.run();
    let s = spots(&h);
    assert_eq!(s.len(), 1);
    assert!(
        (s[0].at[0] - 0.5).abs() < 0.05 && (s[0].at[1] - 0.5).abs() < 0.05,
        "{:?}",
        s[0].at
    );
    assert_ne!(s[0].source, s[0].at);
    assert_eq!(h.state().panel.spots.selected, Some(0));
    // The flat photo looks the same with the spot healed.
    let b = preview_brightness(&mut h);
    assert!((b - 117.0).abs() < 20.0, "{b}");
    // ] makes it larger; Delete removes it; Esc closes the tool.
    let r = s[0].radius;
    h.key_press(egui::Key::CloseBracket);
    h.run();
    assert!(spots(&h)[0].radius > r);
    h.key_press(egui::Key::Delete);
    h.run();
    assert!(spots(&h).is_empty());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().panel.spots.active);
}

#[test]
fn imported_lightroom_presets_are_saved_and_apply_only_their_sliders() {
    let catalog = TempCatalog::new("import-lr-presets");
    let Some(mut h) = app(&catalog) else { return };
    open_gray_photo(&mut h);
    let src_dir = catalog.0.join("lightroom");
    std::fs::create_dir_all(&src_dir).unwrap();
    let xmp = src_dir.join("Bright.xmp");
    let xmp_text = r#"<x:xmpmeta><rdf:RDF><rdf:Description crs:PresetType="Normal"
        crs:Exposure2012="+1.00" crs:ConvertToGrayscale="True"/></rdf:RDF></x:xmpmeta>"#;
    std::fs::write(&xmp, xmp_text).unwrap();
    let template = src_dir.join("Bright.lrtemplate");
    std::fs::write(
        &template,
        r#"s = { title = "Bright", type = "Develop", value = { settings = { Clarity2012 = 20 } } }"#,
    )
    .unwrap();
    let broken = src_dir.join("broken.xmp");
    std::fs::write(&broken, "<rdf:RDF>").unwrap();
    let app = h.state_mut();
    app.import_lightroom_presets(&[xmp.clone(), template, broken]);
    let names: Vec<&str> = app.presets.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Bright", "Bright (2)"]);
    assert!(
        app.status.contains("Imported 2 Lightroom presets"),
        "{}",
        app.status
    );
    assert!(app.status.contains("ConvertToGrayscale"), "{}", app.status);
    assert!(app.status.contains("broken.xmp"), "{}", app.status);
    assert_eq!(
        std::fs::read_to_string(&xmp).unwrap(),
        xmp_text,
        "the original is untouched"
    );
    let photo = app.photo.as_mut().unwrap();
    photo.state.apply_recipe(
        EditRecipe {
            contrast: 30.0,
            ..EditRecipe::default()
        },
        "Contrast",
    );
    app.preset_action(crate::ui::PresetAction::Apply(0));
    let r = app.photo.as_ref().unwrap().state.recipe();
    assert_eq!((r.exposure, r.contrast), (1.0, 30.0));
}

#[test]
fn a_lightroom_catalog_imports_in_the_background_and_reports_what_it_skipped() {
    let catalog = TempCatalog::new("import-lrcat");
    let Some(mut h) = app(&catalog) else { return };
    h.get_by_label("Import Lightroom catalog...");
    let dir = catalog.0.join("lightroom");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("scan.JPG"), b"jpeg").unwrap();
    let lrcat = dir.join("Lightroom Catalog.lrcat");
    let root = format!("{}/", dir.display());
    rawlab_core::synthetic::lightroom_catalog(
        &lrcat,
        &root,
        None,
        &[
            ("", "scan", "JPG", 0.0, 0.0, "", None, None, 0),
            ("", "gone", "ARW", 3.0, 0.0, "", None, None, 0),
        ],
    )
    .unwrap();
    let before = std::fs::read(&lrcat).unwrap();
    let ctx = h.ctx.clone();
    h.state_mut().import_lightroom_catalog(lrcat.clone(), &ctx);
    assert!(h.state().importing.is_some());
    assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
    h.run();
    let status = h.state().status.clone();
    assert!(h.state().importing.is_none(), "{status}");
    assert!(status.starts_with("No photos were added"), "{status}");
    assert!(status.contains("1 file that is not RAW"), "{status}");
    assert!(status.contains("1 original was not found"), "{status}");
    assert_eq!(std::fs::read(&lrcat).unwrap(), before, "the catalog is only read");
}

#[test]
fn a_new_smart_collection_is_stored_shown_and_counted() {
    use rawlab_core::catalog::{Rule, SmartRules};
    use rawlab_core::{Flag, PhotoId};

    use crate::state::{CollectionAction, Mark};
    let catalog = TempCatalog::new("smart-collection");
    let Some(mut h) = app(&catalog) else { return };
    let app = h.state_mut();
    app.library.set_photos(listed_photos(3), |_| true);
    app.library.set_mark(&[PhotoId(2)], Mark::Flag(Flag::Pick));
    app.library.collection_draft_mut().start_smart(None);
    let picks = SmartRules {
        rules: vec![Rule::Flag { flag: Flag::Pick }],
        ..SmartRules::default()
    };
    app.collection_action(CollectionAction::CreateSmart {
        name: "Picks".into(),
        rules: picks,
    });
    assert_eq!(
        app.library.collection_draft_mut().smart,
        None,
        "the editor closes"
    );
    let id = app.library.source().expect("the new collection is shown");
    let shown: Vec<PhotoId> = app.library.photos().iter().map(|p| p.id).collect();
    assert_eq!(shown, [PhotoId(2)]);
    assert_eq!(
        app.status,
        "Created the smart collection \"Picks\"; it holds 1 photo."
    );
    let stored = app.catalog.as_ref().unwrap().collections().unwrap();
    assert_eq!(stored.len(), 1);

    let any_flag = SmartRules {
        rules: vec![Rule::Flag {
            flag: Flag::Unflagged,
        }],
        ..SmartRules::default()
    };
    app.collection_action(CollectionAction::SetRules(id, any_flag));
    assert_eq!(app.library.photos().len(), 2);
    assert_eq!(app.status, "Changed the rules of \"Picks\"; it holds 2 photos.");
    h.run();
}

#[test]
fn cmd_quote_makes_a_virtual_copy_with_its_own_edits() {
    use rawlab_core::EditRecipe;
    use rawlab_core::catalog::NewPhoto;
    let catalog = TempCatalog::new("virtual-copy");
    let Some(mut h) = app(&catalog) else { return };
    let app = h.state_mut();
    let c = app.catalog.as_mut().unwrap();
    let photo = NewPhoto {
        path: std::path::PathBuf::from("/photos/DSC01.ARW"),
        file_size: 1,
        ..Default::default()
    };
    let id = c.add(&photo, None).unwrap().0;
    let bright = EditRecipe {
        exposure: 1.0,
        ..EditRecipe::default()
    };
    c.save_recipe(id, &bright).unwrap();
    app.refresh_library();
    app.library.select(Some(id));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Quote);
    h.run();
    let app = h.state_mut();
    let copy = app.library.selected().expect("the copy is selected");
    assert_ne!(copy, id);
    let listed = app.library.photo(copy).unwrap();
    assert_eq!(listed.copy, Some((id, "Copy 1".to_string())));
    assert_eq!(listed.path, app.library.photo(id).unwrap().path);
    assert!(app.status.contains("DSC01.ARW (Copy 1)"), "{}", app.status);
    let c = app.catalog.as_ref().unwrap();
    assert_eq!(c.recipe(copy).unwrap().exposure, 1.0);
    assert_eq!(app.library.photos().len(), 2);
}

/// A catalog photo opened in Develop from a synthetic decode, with its id.
fn open_catalog_photo(h: &mut Harness<'_, RawlabApp>, id: rawlab_core::PhotoId) {
    let path = h.state().library.photo(id).unwrap().path.clone();
    let request = OpenRequest {
        path,
        id: Some(id),
        recipe: EditRecipe::default(),
        history: None,
    };
    let frame = flat_frame(240, 160, [0.18, 0.18, 0.18]);
    let proxy = std::sync::Arc::new(rawlab_core::AnalysisProxy::from_frame(&frame));
    let ctx = h.ctx.clone();
    h.state_mut().photo_decoded(
        Box::new(request),
        Ok((Box::new(frame), proxy, Duration::ZERO)),
        &ctx,
    );
    h.run();
}

#[test]
fn a_copy_made_in_develop_takes_unsaved_edits_and_goes_with_its_original() {
    use rawlab_core::catalog::NewPhoto;
    let catalog = TempCatalog::new("virtual-copy-develop");
    let Some(mut h) = app(&catalog) else { return };
    let app = h.state_mut();
    let photo = NewPhoto {
        path: std::path::PathBuf::from("/photos/DSC02.ARW"),
        file_size: 1,
        ..Default::default()
    };
    let id = app.catalog.as_mut().unwrap().add(&photo, None).unwrap().0;
    app.refresh_library();
    open_catalog_photo(&mut h, id);
    h.state_mut().show_develop();
    let unsaved = EditRecipe {
        exposure: 2.0,
        ..EditRecipe::default()
    };
    h.state_mut()
        .photo
        .as_mut()
        .unwrap()
        .state
        .apply_recipe(unsaved, "Brighter");
    // Cmd+' at once, before the autosave.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Quote);
    h.run();
    let copy = h.state().library.copies_of(id)[0];
    assert_eq!(h.state().library.selected(), Some(copy));
    // Develop moves on to the copy (here its synthetic original is not on disk).
    assert!(h.state().status.contains("missing"), "{}", h.state().status);
    assert_eq!(
        h.state().catalog.as_ref().unwrap().recipe(copy).unwrap().exposure,
        2.0,
        "the copy starts from what is on screen"
    );

    // Removing the original while its copy is open closes the copy too.
    open_catalog_photo(&mut h, copy);
    assert_eq!(h.state().photo.as_ref().and_then(|p| p.id), Some(copy));
    h.state_mut().remove_photo(id);
    let app = h.state();
    assert!(app.photo.is_none(), "the open copy is gone with its original");
    assert!(app.library.photos().is_empty());
    assert!(app.catalog.as_ref().unwrap().photos().unwrap().is_empty());
}

#[test]
fn an_exported_jpeg_carries_its_color_space_profile_and_typed_copyright() {
    use rawlab_core::presets::ExportFolder;

    let catalog = TempCatalog::new("export-metadata");
    let Some(mut h) = app(&catalog) else {
        eprintln!("skipped: no GPU");
        return;
    };
    open_gray_photo(&mut h);
    let out = catalog.0.join("exports");
    std::fs::create_dir_all(&out).unwrap();
    h.state_mut().export_options.folder = ExportFolder::Folder(out.clone());
    h.state_mut().export_options.metadata.copyright = "© 2026 Test".into();
    let p3 = rawlab_core::export::OutputSpace::DisplayP3;
    h.state_mut().export_options.settings.color_space = p3;
    let ctx = h.ctx.clone();
    assert!(h.state_mut().start_export(&ctx));
    assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
    h.run();
    let status = h.state().status.clone();
    let bytes = std::fs::read(out.join("synthetic.jpg")).unwrap_or_else(|e| panic!("{e}: {status}"));
    let has = |part: &[u8]| bytes.windows(part.len()).any(|w| w == part);
    // The profile fits in one APP2 segment, so it appears whole.
    assert!(has(b"ICC_PROFILE\0\x01\x01"));
    assert!(
        has(rawlab_core::export::icc_profile(p3)),
        "Display P3 profile embedded"
    );
    assert!(has(b"Exif\0\0II*\0"), "an EXIF block");
    assert!(has("© 2026 Test".as_bytes()), "copyright written");
    assert!(has(b"rawlab\0"), "software written");
}

#[test]
fn a_16_bit_tiff_export_writes_a_tif_file() {
    use rawlab_core::export::FileFormat;
    use rawlab_core::presets::ExportFolder;

    let catalog = TempCatalog::new("export-tiff");
    let Some(mut h) = app(&catalog) else {
        eprintln!("skipped: no GPU");
        return;
    };
    open_gray_photo(&mut h);
    let out = catalog.0.join("exports");
    std::fs::create_dir_all(&out).unwrap();
    h.state_mut().export_options.folder = ExportFolder::Folder(out.clone());
    h.state_mut().export_options.settings.format = FileFormat::Tiff;
    let ctx = h.ctx.clone();
    assert!(h.state_mut().start_export(&ctx));
    assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
    h.run();
    let status = h.state().status.clone();
    let bytes = std::fs::read(out.join("synthetic.tif")).unwrap_or_else(|e| panic!("{e}: {status}"));
    assert_eq!(&bytes[..4], b"II*\0");
    // 240 x 160 pixels, 3 channels of 2 bytes, after the tags.
    assert!(bytes.len() > 240 * 160 * 6, "{} bytes", bytes.len());
    // Mid gray in 16 bits: the last pixel's red, little-endian, is well inside 0..65535.
    let n = bytes.len();
    let red = u16::from_le_bytes([bytes[n - 6], bytes[n - 5]]);
    assert!((10_000..55_000).contains(&red), "{red}");
}

#[test]
fn output_sharpening_makes_an_exported_edge_crisper() {
    use rawlab_core::export::{BitDepth, FileFormat, OutputSharpening, SharpenAmount, SharpenFor};
    use rawlab_core::presets::ExportFolder;

    let catalog = TempCatalog::new("export-sharpen");
    let Some(mut h) = app(&catalog) else {
        eprintln!("skipped: no GPU");
        return;
    };
    // Dark on the left half, light on the right.
    let mut frame = flat_frame(240, 160, [0.05, 0.05, 0.05]);
    let light = flat_frame(240, 160, [0.4, 0.4, 0.4]);
    for (i, v) in frame.data.iter_mut().enumerate() {
        if i % 240 >= 120 {
            *v = light.data[i];
        }
    }
    open_frame(&mut h, frame);
    // Contrast across the edge (0..255) in a TIFF of `depth` exported into `dir`.
    let mut export = |dir: &str, depth: BitDepth, sharpening: OutputSharpening| {
        let out = catalog.0.join(dir);
        std::fs::create_dir_all(&out).unwrap();
        let options = &mut h.state_mut().export_options;
        options.folder = ExportFolder::Folder(out.clone());
        options.settings.format = FileFormat::Tiff;
        options.settings.bit_depth = depth;
        options.settings.sharpening = sharpening;
        let ctx = h.ctx.clone();
        assert!(h.state_mut().start_export(&ctx));
        assert!(h.state().jobs.wait_idle(Duration::from_secs(60)));
        h.run();
        let status = h.state().status.clone();
        let bytes = std::fs::read(out.join("synthetic.tif")).unwrap_or_else(|e| panic!("{e}: {status}"));
        // The pixels end the file: 240 x 160, 3 channels of 1 or 2 bytes.
        let bytes_per = usize::from(depth.bits() / 8);
        let start = bytes.len() - 240 * 160 * 3 * bytes_per;
        let green = |x: usize| {
            let at = start + ((80 * 240 + x) * 3 + 1) * bytes_per;
            match depth {
                BitDepth::Eight => i32::from(bytes[at]),
                BitDepth::Sixteen => i32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]])) / 257,
            }
        };
        green(121) - green(118)
    };
    let sharpening = OutputSharpening {
        on: true,
        target: SharpenFor::Screen,
        amount: SharpenAmount::High,
    };
    for (depth, name) in [(BitDepth::Eight, "8"), (BitDepth::Sixteen, "16")] {
        let plain = export(&format!("plain{name}"), depth, OutputSharpening::default());
        let sharp = export(&format!("sharp{name}"), depth, sharpening);
        assert!(plain > 20, "{name} bits: the edge is visible: {plain}");
        assert!(sharp > plain, "{name} bits: sharpened {sharp}, plain {plain}");
    }
}

#[test]
fn a_library_with_photos_is_backed_up_when_it_opens_and_on_request() {
    use rawlab_core::catalog::{NewPhoto, list_backups};
    let catalog = TempCatalog::new("backup");
    let Some(mut h) = app(&catalog) else {
        eprintln!("skipped: no GPU");
        return;
    };
    let folder = h.state().library_folder.clone().expect("a library is open");
    // An empty library has nothing to lose, so opening it made no backup.
    assert!(h.state().jobs.wait_idle(Duration::from_secs(30)));
    h.run();
    assert!(list_backups(&folder).is_empty());

    let app = h.state_mut();
    let photo = NewPhoto {
        path: PathBuf::from("/photos/DSC01.ARW"),
        file_size: 1,
        ..Default::default()
    };
    app.catalog.as_mut().unwrap().add(&photo, None).unwrap();
    // Opening it again: the weekly backup is due, as there is none yet. It runs quietly.
    app.open_library(&folder, false);
    let status = app.status.clone();
    h.run();
    assert!(h.state().jobs.wait_idle(Duration::from_secs(30)));
    h.run();
    let backups = list_backups(&folder);
    assert_eq!(backups.len(), 1, "{}", h.state().status);
    assert_eq!(
        h.state().status,
        status,
        "a scheduled backup does not take the status bar"
    );
    assert_eq!(
        rawlab_core::Catalog::read_library_id(&backups[0].0),
        h.state().catalog.as_ref().unwrap().library_id().ok()
    );

    // Opening it again within the week makes no other one.
    h.state_mut().open_library(&folder, false);
    h.run();
    assert!(h.state().jobs.wait_idle(Duration::from_secs(30)));
    h.run();
    assert_eq!(list_backups(&folder).len(), 1);

    // File > Back up catalog now always makes one, and says where.
    h.state_mut().back_up_catalog_now();
    h.run();
    assert!(h.state().jobs.wait_idle(Duration::from_secs(30)));
    h.run();
    assert_eq!(list_backups(&folder).len(), 2);
    assert!(
        h.state().status.starts_with("Catalog backed up to"),
        "{}",
        h.state().status
    );
}

#[test]
fn closing_the_library_stops_its_backup_and_keeps_the_closing_message() {
    let catalog = TempCatalog::new("backup-close");
    let Some(mut h) = app(&catalog) else {
        eprintln!("skipped: no GPU");
        return;
    };
    let folder = h.state().library_folder.clone().expect("a library is open");
    h.state_mut().back_up_catalog_now();
    // One frame starts the backup on its worker; close at once.
    h.step();
    h.state_mut().close_library_and_forget();
    assert!(h.state().jobs.wait_idle(Duration::from_secs(30)));
    h.run();
    assert!(
        h.state().status.starts_with("Library closed"),
        "{}",
        h.state().status
    );
    // Stopped or finished, it left no half-written file.
    let partials = std::fs::read_dir(folder.join("Backups"))
        .map(|d| {
            d.flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
                .count()
        })
        .unwrap_or(0);
    assert_eq!(partials, 0);
}

#[test]
fn cmd_s_saves_the_selected_photos_metadata_beside_the_original() {
    use rawlab_core::catalog::NewPhoto;
    use rawlab_core::sidecar::sidecar_recipe;
    let catalog = TempCatalog::new("sidecar");
    let Some(mut h) = app(&catalog) else {
        eprintln!("skipped: no GPU");
        return;
    };
    let originals = catalog.0.join("originals");
    std::fs::create_dir_all(&originals).unwrap();
    let raw = originals.join("DSC01.ARW");
    std::fs::write(&raw, b"raw").unwrap();
    let app = h.state_mut();
    let c = app.catalog.as_mut().unwrap();
    let id = c
        .add(
            &NewPhoto {
                path: raw.clone(),
                file_size: 3,
                ..Default::default()
            },
            None,
        )
        .unwrap()
        .0;
    let warm = rawlab_core::EditRecipe {
        exposure: 0.5,
        ..Default::default()
    };
    c.save_recipe(id, &warm).unwrap();
    c.set_rating(&[id], 5).unwrap();
    app.refresh_library();
    app.library.select(Some(id));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    assert!(h.state().jobs.wait_idle(Duration::from_secs(30)));
    h.run();
    let status = h.state().status.clone();
    assert_eq!(status, "Saved metadata to 1 XMP file.");
    let text = std::fs::read_to_string(originals.join("DSC01.xmp")).unwrap();
    assert!(text.contains("xmp:Rating=\"5\""), "{text}");
    assert_eq!(sidecar_recipe(&text).unwrap().unwrap(), warm);
    assert_eq!(std::fs::read(&raw).unwrap(), b"raw");
}

#[test]
fn closing_the_library_while_saving_metadata_keeps_the_closing_message() {
    use rawlab_core::catalog::NewPhoto;
    let catalog = TempCatalog::new("sidecar-close");
    let Some(mut h) = app(&catalog) else {
        eprintln!("skipped: no GPU");
        return;
    };
    let raw = catalog.0.join("DSC01.ARW");
    std::fs::write(&raw, b"raw").unwrap();
    let app = h.state_mut();
    let photo = NewPhoto {
        path: raw,
        file_size: 3,
        ..Default::default()
    };
    let id = app.catalog.as_mut().unwrap().add(&photo, None).unwrap().0;
    app.refresh_library();
    app.library.select(Some(id));
    let ctx = h.ctx.clone();
    h.state_mut().save_metadata_to_files(&ctx);
    h.state_mut().close_library_and_forget();
    assert!(h.state().jobs.wait_idle(Duration::from_secs(30)));
    h.run();
    assert!(
        h.state().status.starts_with("Library closed"),
        "{}",
        h.state().status
    );
    assert!(!h.state().can_save_metadata());
}
