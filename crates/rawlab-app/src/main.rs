//! rawlab desktop app.

mod app;
mod jobs;
mod state;
mod ui;

use std::path::PathBuf;
use std::sync::Arc;

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let initial_file = std::env::args_os().nth(1).map(PathBuf::from);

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
        Box::new(move |cc| Ok(Box::new(app::RawlabApp::new(cc, initial_file)?))),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}
