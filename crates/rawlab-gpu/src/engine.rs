//! [`Engine`]: the one handle the app uses for everything on the GPU.

use rawlab_core::develop::Demosaic;
use rawlab_core::{DevelopParams, RawFrame, ViewOptions};

use crate::GpuError;
use crate::device::Headless;
use crate::image::GpuImage;
use crate::pipelines::{Pipelines, create_output_texture};

/// Everything the app needs from the GPU, in one handle: device, queue and compiled pipelines.
#[derive(Clone)]
pub struct Engine {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pipelines: std::sync::Arc<Pipelines>,
}

impl Engine {
    /// Use a device the UI already created (eframe's), so textures can be shown directly.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let pipelines = std::sync::Arc::new(Pipelines::new(&device));
        Self {
            device,
            queue,
            pipelines,
        }
    }

    /// A window-less engine for tools, benchmarks and tests.
    pub fn headless() -> Result<Self, GpuError> {
        let h = Headless::new()?;
        Ok(Self::new(h.device, h.queue))
    }

    /// Run the once-per-photo GPU passes, demosaicing with `demosaic` (from the recipe's
    /// process version, `Demosaic::for_process`).
    pub fn load(&self, frame: &RawFrame, demosaic: Demosaic) -> Result<GpuImage, GpuError> {
        GpuImage::upload(&self.device, &self.queue, &self.pipelines, frame, demosaic)
    }

    /// Render a preview of `size` pixels into `target`, creating or resizing it when needed.
    /// Returns true when the texture was (re)created, so the UI must re-register it.
    pub fn render_preview(
        &self,
        image: &GpuImage,
        params: &DevelopParams,
        target: &mut Option<wgpu::Texture>,
        size: (u32, u32),
    ) -> bool {
        self.render_view(image, params, &ViewOptions::default(), target, size)
    }

    /// [`Self::render_preview`] of the part `view.window` of the cropped picture (zoom), with
    /// the clipping overlay when `view` asks for it. At 1:1 the window covers as many photo
    /// pixels as `size`, so only the visible part is rendered, at full resolution.
    pub fn render_view(
        &self,
        image: &GpuImage,
        params: &DevelopParams,
        view: &ViewOptions,
        target: &mut Option<wgpu::Texture>,
        size: (u32, u32),
    ) -> bool {
        let recreate = target.as_ref().is_none_or(|t| (t.width(), t.height()) != size);
        if recreate {
            *target = Some(create_output_texture(&self.device, size.0, size.1));
        }
        let tex = target.as_ref().expect("created above");
        self.pipelines
            .render_view(&self.device, &self.queue, image, params, view, tex);
        recreate
    }

    /// Render the cropped picture at full resolution and return tightly packed RGBA8 sRGB pixels.
    pub fn render_full_rgba(
        &self,
        image: &GpuImage,
        params: &DevelopParams,
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        self.pipelines
            .render_full_rgba(&self.device, &self.queue, image, params)
    }

    /// Render at `size` (a resized export) and return tightly packed RGBA8 sRGB pixels.
    pub fn render_rgba(
        &self,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        self.pipelines
            .render_rgba(&self.device, &self.queue, image, params, size)
    }

    /// Render at `size` and return tightly packed RGBA pixels at 16 bits per channel, for a
    /// 16-bit TIFF. Blocks like [`Self::render_rgba`].
    pub fn render_rgba16(
        &self,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u16>), GpuError> {
        self.pipelines
            .render_rgba16(&self.device, &self.queue, image, params, size)
    }

    /// Build `image`'s Texture, Clarity and Dehaze guides now if they are not built yet, without
    /// waiting for the GPU. The app calls this when the pointer reaches one of those sliders.
    pub fn prepare_guides(&self, image: &GpuImage) {
        image.local_textures(&self.device, &self.queue, &self.pipelines);
    }

    /// Average camera RGB (before white balance) of the `2 * half + 1` pixel block around
    /// `uv` on the sensor image, for the white balance eyedropper. Blocks briefly.
    pub fn sample_camera_rgb(&self, image: &GpuImage, uv: [f32; 2], half: u32) -> Result<[f32; 3], GpuError> {
        crate::sample::sample_camera_rgb(&self.device, &self.queue, image, uv, half)
    }

    /// Call `done` once the GPU has finished all work submitted so far (render timing).
    pub fn on_work_done(&self, done: impl FnOnce() + Send + 'static) {
        self.queue.on_submitted_work_done(done);
    }

    /// GPU memory in use on this device, in bytes, for the long-session soak test. `None`
    /// where the backend keeps no report (Metal); Vulkan and DX12 report it.
    pub fn gpu_memory_bytes(&self) -> Option<u64> {
        self.device
            .generate_allocator_report()
            .map(|r| r.total_allocated_bytes)
    }

    /// The longest side of a photo this device can develop (its largest texture).
    pub fn max_image_side(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// Wait until all submitted GPU work has finished (benchmarks and tests).
    pub fn wait_idle(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}
