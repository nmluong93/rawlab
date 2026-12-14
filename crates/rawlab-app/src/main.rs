//! rawlab desktop app.

mod app;
mod jobs;
mod state;
mod ui;

use std::sync::Arc;

use state::{LaunchArgs, smoke_test_done};

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let args = LaunchArgs::parse(std::env::args_os().skip(1)).map_err(|e| anyhow::anyhow!(e))?;

    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("rawlab")
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    // Ask for the adapter's largest texture size so big RAW files fit on the GPU.
    if let egui_wgpu::WgpuSetup::CreateNew(create) = &mut options.wgpu_options.wgpu_setup {
        create.device_descriptor = Arc::new(|adapter| wgpu::DeviceDescriptor {
            label: Some("rawlab"),
            required_limits: rawlab_gpu::required_limits(adapter),
            ..Default::default()
        });
    }

    eframe::run_native(
        "rawlab",
        options,
        Box::new(move |cc| {
            Ok(if args.smoke_test {
                // A throwaway catalog, so the smoke test never touches the user's.
                let dir = std::env::temp_dir().join(format!("rawlab-smoke-{}", std::process::id()));
                let app = app::RawlabApp::with_catalog(cc, args.file, Some(dir.join("catalog.db")))?;
                Box::new(SmokeTest { app, frames: 0, dir })
            } else {
                Box::new(app::RawlabApp::new(cc, args.file)?)
            })
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    if args.smoke_test {
        println!("smoke test passed: window opened and drew frames");
    }
    Ok(())
}

/// `--smoke-test`: runs the real app in a real window, then closes it after a few frames.
/// Only the smoke test wraps the app, so a normal launch is untouched.
struct SmokeTest {
    app: app::RawlabApp,
    frames: u32,
    /// The throwaway catalog's folder, removed on exit.
    dir: std::path::PathBuf,
}

impl eframe::App for SmokeTest {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
        self.frames += 1;
        if smoke_test_done(self.frames) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ui.ctx().request_repaint();
        }
    }

    fn on_exit(&mut self) {
        self.app.on_exit();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
