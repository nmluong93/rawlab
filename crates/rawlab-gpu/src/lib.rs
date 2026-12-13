//! GPU develop pipeline.
//!
//! - [`GpuImage::upload`] runs once per photo: sensor data in, demosaiced linear camera RGB out,
//!   kept on the GPU as a half-float texture with a mip chain.
//! - [`Pipelines::render`] runs on every change: one fused per-pixel pass that writes an
//!   8-bit sRGB texture the UI can show directly, at any size.
//! - [`Pipelines::render_full_rgba`] runs the same pass at full resolution for export.

use rawlab_core::{DevelopParams, Orientation, RawFrame};
use wgpu::util::DeviceExt;

pub use wgpu;

/// Format of every rendered output: gamma-encoded sRGB in 8 bits, as egui expects.
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const BASE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    #[error("no usable GPU adapter was found")]
    NoAdapter,
    #[error("could not open the GPU device: {0}")]
    Device(String),
    #[error("image is {0}x{1} pixels but this GPU allows at most {2} per side")]
    TooLarge(u32, u32, u32),
    #[error("reading the rendered image back from the GPU failed: {0}")]
    Readback(String),
}

/// Device limits rawlab asks for: the adapter's own maximum texture size, so 61 MP files fit.
pub fn required_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let supported = adapter.limits();
    wgpu::Limits {
        max_texture_dimension_2d: supported.max_texture_dimension_2d,
        ..wgpu::Limits::downlevel_defaults().using_resolution(supported.clone())
    }
}

/// A device and queue created without a window, for export tools, benchmarks and tests.
pub struct Headless {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
}

impl Headless {
    pub fn new() -> Result<Self, GpuError> {
        pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    ..Default::default()
                })
                .await
                .map_err(|_| GpuError::NoAdapter)?;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("rawlab headless"),
                    required_limits: required_limits(&adapter),
                    ..Default::default()
                })
                .await
                .map_err(|e| GpuError::Device(e.to_string()))?;
            Ok(Self {
                device,
                queue,
                adapter_name: adapter.get_info().name,
            })
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DemosaicUniform {
    cfa: [u32; 4],
    black: [f32; 4],
    info: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DevelopUniform {
    wb: [f32; 4],
    cam_to_rgb: [[f32; 4]; 3],
    rgb_to_out: [[f32; 4]; 3],
    orient: [[f32; 4]; 2],
    tone_a: [f32; 4],
    tone_b: [f32; 4],
    color: [f32; 4],
    hsl: [[f32; 4]; 8],
    curve: [[f32; 4]; rawlab_core::curve::LUT_SIZE],
}

fn rows(m: &[[f32; 3]; 3]) -> [[f32; 4]; 3] {
    m.map(|r| [r[0], r[1], r[2], 0.0])
}

impl DevelopUniform {
    fn new(p: &DevelopParams, orientation: Orientation, lod: f32) -> Self {
        let o = orientation.display_to_source();
        Self {
            wb: [p.wb[0], p.wb[1], p.wb[2], 0.0],
            cam_to_rgb: rows(&p.cam_to_rgb),
            rgb_to_out: rows(&p.rgb_to_out),
            orient: [[o[0][0], o[0][1], o[0][2], 0.0], [o[1][0], o[1][1], o[1][2], 0.0]],
            tone_a: [p.exposure_gain, p.contrast, p.highlights, p.shadows],
            tone_b: [p.whites, p.blacks, lod, 0.0],
            color: [
                p.vibrance,
                p.saturation,
                if p.curve_on { 1.0 } else { 0.0 },
                if p.color_on { 1.0 } else { 0.0 },
            ],
            hsl: p.hsl,
            curve: p.curve.map(|e| [e[0], e[1], e[2], 0.0]),
        }
    }
}

fn shader(device: &wgpu::Device, label: &str, body: &str) -> wgpu::ShaderModule {
    let src = format!("{}\n{}", include_str!("shaders/fullscreen.wgsl"), body);
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    })
}

fn fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    module: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn run_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[]);
    pass.draw(0..3, 0..1);
}

/// Compiled shaders and samplers. Create once per device.
pub struct Pipelines {
    demosaic: wgpu::RenderPipeline,
    downsample: wgpu::RenderPipeline,
    develop: wgpu::RenderPipeline,
    linear_sampler: wgpu::Sampler,
    trilinear_sampler: wgpu::Sampler,
    /// Preview submissions the GPU may not have finished yet, oldest first. See
    /// [`MAX_PREVIEWS_IN_FLIGHT`].
    previews_in_flight: std::sync::Mutex<std::collections::VecDeque<wgpu::SubmissionIndex>>,
}

/// Most preview renders queued on the GPU at once. A new preview first waits for older ones,
/// like a display that shows at most this many frames ahead. Without a limit, a caller that
/// renders previews in a loop can queue hundreds of thousands of command buffers. On macOS CI
/// (Apple paravirtual GPU) that flood made the GPU stop executing this process's work: exports
/// read back all zeros, first too early and then for good (issue 8). Metal reports such
/// command buffers as failed, and wgpu 30 treats them as completed without an error.
pub const MAX_PREVIEWS_IN_FLIGHT: usize = 2;

impl Pipelines {
    pub fn new(device: &wgpu::Device) -> Self {
        let demosaic = shader(device, "demosaic", include_str!("shaders/demosaic.wgsl"));
        let downsample = shader(device, "downsample", include_str!("shaders/downsample.wgsl"));
        let develop = shader(device, "develop", include_str!("shaders/develop.wgsl"));
        let sampler = |label, mip| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: mip,
                ..Default::default()
            })
        };
        Self {
            demosaic: fullscreen_pipeline(device, "demosaic", &demosaic, BASE_FORMAT),
            downsample: fullscreen_pipeline(device, "downsample", &downsample, BASE_FORMAT),
            develop: fullscreen_pipeline(device, "develop", &develop, OUTPUT_FORMAT),
            linear_sampler: sampler("linear", wgpu::MipmapFilterMode::Nearest),
            trilinear_sampler: sampler("trilinear", wgpu::MipmapFilterMode::Linear),
            previews_in_flight: Default::default(),
        }
    }

    /// Render a developed view of `image` into `target` (an [`OUTPUT_FORMAT`] texture).
    /// The target's size decides the resolution; smaller targets read a smaller mip level.
    pub fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        target: &wgpu::Texture,
    ) -> wgpu::SubmissionIndex {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("develop"),
        });
        self.encode_render(queue, &mut encoder, image, &image.preview_binding, params, target);
        let mut in_flight = self.previews_in_flight.lock().unwrap_or_else(|e| e.into_inner());
        // Wait for the oldest previews before queuing another, so at most
        // MAX_PREVIEWS_IN_FLIGHT are pending.
        while in_flight.len() >= MAX_PREVIEWS_IN_FLIGHT {
            let oldest = in_flight.pop_front().expect("non-empty");
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: Some(oldest),
                timeout: None,
            });
        }
        let index = queue.submit([encoder.finish()]);
        in_flight.push_back(index.clone());
        index
    }

    /// Number of preview renders that may still be running on the GPU (tests).
    #[cfg(test)]
    fn previews_in_flight(&self) -> usize {
        self.previews_in_flight.lock().map(|q| q.len()).unwrap_or(0)
    }

    /// Develop parameters for rendering `image` into `target`. The target's size picks the mip
    /// level to read.
    fn develop_uniform(image: &GpuImage, params: &DevelopParams, target: &wgpu::Texture) -> DevelopUniform {
        let (dw, dh) = image.display_size();
        let scale = (dw as f32 / target.width().max(1) as f32).max(dh as f32 / target.height().max(1) as f32);
        let lod = scale.max(1.0).log2().min((image.mip_levels - 1) as f32);
        DevelopUniform::new(params, image.orientation, lod)
    }

    fn encode_render(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        image: &GpuImage,
        binding: &DevelopBinding,
        params: &DevelopParams,
        target: &wgpu::Texture,
    ) {
        let uniform = Self::develop_uniform(image, params, target);
        queue.write_buffer(&binding.uniform, 0, bytemuck::bytes_of(&uniform));
        self.encode_pass(encoder, binding, target);
    }

    fn encode_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        binding: &DevelopBinding,
        target: &wgpu::Texture,
    ) {
        let view = target.create_view(&Default::default());
        run_pass(encoder, "develop", &view, &self.develop, &binding.bind);
    }

    /// Render at full resolution and read the pixels back as tightly packed RGBA8 (sRGB).
    /// Blocks until the GPU is done, so call it off the UI thread. Safe to run while other
    /// threads render previews of the same image.
    pub fn render_full_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        self.render_rgba(device, queue, image, params, image.display_size())
    }

    /// Render at `size` (for a resized export) and read the pixels back as tightly packed RGBA8.
    /// Downscaling reads the mip chain, like the preview. Blocks like [`Self::render_full_rgba`].
    pub fn render_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        retry_incomplete(|| self.render_rgba_once(device, queue, image, params, size))
    }

    fn render_rgba_once(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        let (w, h) = (size.0.max(1), size.1.max(1));
        let max = device.limits().max_texture_dimension_2d;
        if w > max || h > max {
            return Err(GpuError::TooLarge(w, h, max));
        }
        let target = create_output_texture(device, w, h);
        let padded_row =
            (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export readback"),
            size: padded_row as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("export"),
        });
        // Export gets its own uniform buffer, filled when it is created. It runs on a worker
        // thread while the UI keeps rendering previews: sharing the preview buffer would let a
        // slider change leak into the file. Filling it at creation also leaves no staged
        // `queue.write_buffer` to interleave with the UI thread's submits; on macOS CI an
        // export rendered next to concurrent previews once came back completely wrong.
        let uniform = Self::develop_uniform(image, params, &target);
        let binding = DevelopBinding::with_contents(device, self, &image.base, &uniform);
        self.encode_pass(&mut encoder, &binding, &target);
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        rx.recv()
            .map_err(|e| GpuError::Readback(e.to_string()))?
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        let data = slice
            .get_mapped_range()
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in data.chunks_exact(padded_row as usize) {
            out.extend_from_slice(&row[..(w * 4) as usize]);
        }
        drop(data);
        readback.unmap();
        Ok((w, h, out))
    }
}

/// Times an export render is tried before an incomplete readback becomes an error.
const EXPORT_ATTEMPTS: usize = 3;

/// The develop shader writes alpha 1 to every pixel, so a readback with any other alpha did
/// not get the finished render. If the shader ever writes other alpha values, this check must
/// change with it; `develop_output_is_opaque` fails first to point here. On macOS CI's virtual GPU, an export rendered while another
/// thread kept submitting previews now and then read back all zeros, as if the readback had
/// been mapped before the GPU wrote it. The cause is outside rawlab (not proven which layer);
/// this check makes sure such a result is never written to a file. Tracked in issue 8.
fn readback_is_complete(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

/// Run `render` until it returns a complete image, at most [`EXPORT_ATTEMPTS`] times.
fn retry_incomplete(
    mut render: impl FnMut() -> Result<(u32, u32, Vec<u8>), GpuError>,
) -> Result<(u32, u32, Vec<u8>), GpuError> {
    for attempt in 1..=EXPORT_ATTEMPTS {
        let (w, h, px) = render()?;
        if readback_is_complete(&px) {
            return Ok((w, h, px));
        }
        log::warn!(
            "export readback {attempt} of {EXPORT_ATTEMPTS} came back unfinished ({w}x{h}); \
             see rawlab issue 8"
        );
    }
    Err(GpuError::Readback(format!(
        "the GPU returned an unfinished image {EXPORT_ATTEMPTS} times"
    )))
}

/// Create a texture that [`Pipelines::render`] can draw into and the UI can display.
pub fn create_output_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("develop output"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: OUTPUT_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// A photo living on the GPU: demosaiced linear camera RGB with a full mip chain.
pub struct GpuImage {
    width: u32,
    height: u32,
    orientation: Orientation,
    mip_levels: u32,
    base: wgpu::Texture,
    /// Uniform buffer and bind group for preview renders, reused for every slider change.
    preview_binding: DevelopBinding,
}

/// A develop uniform buffer and the bind group that reads it with an image's base texture.
/// Updated in place with `queue.write_buffer`, so a render allocates nothing on the GPU.
struct DevelopBinding {
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl DevelopBinding {
    fn new(device: &wgpu::Device, pipelines: &Pipelines, base: &wgpu::Texture) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("develop params"),
            size: std::mem::size_of::<DevelopUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self::from_buffer(device, pipelines, base, uniform)
    }

    /// A binding whose buffer already holds `contents`, with no staged write to wait for.
    fn with_contents(
        device: &wgpu::Device,
        pipelines: &Pipelines,
        base: &wgpu::Texture,
        contents: &DevelopUniform,
    ) -> Self {
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("develop params (export)"),
            contents: bytemuck::bytes_of(contents),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        Self::from_buffer(device, pipelines, base, uniform)
    }

    fn from_buffer(
        device: &wgpu::Device,
        pipelines: &Pipelines,
        base: &wgpu::Texture,
        uniform: wgpu::Buffer,
    ) -> Self {
        let base_view = base.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("develop"),
            layout: &pipelines.develop.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&base_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&pipelines.trilinear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        Self { uniform, bind }
    }
}

impl GpuImage {
    /// Upload sensor data and run the once-per-photo passes (demosaic, mip chain).
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &Pipelines,
        frame: &RawFrame,
    ) -> Result<Self, GpuError> {
        let (w, h) = (frame.width, frame.height);
        let max = device.limits().max_texture_dimension_2d;
        if w > max || h > max {
            return Err(GpuError::TooLarge(w, h, max));
        }
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };

        let raw = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("raw sensor data"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R16Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&frame.data),
        );

        let mip_levels = 32 - w.max(h).leading_zeros();
        let base = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("base image"),
            size,
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: BASE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let level_view = |level: u32| {
            base.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };

        let uniform = DemosaicUniform {
            cfa: frame.cfa.map(u32::from),
            black: frame.black,
            info: [frame.white, w as f32, h as f32, 0.0],
        };
        let ubuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("demosaic params"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let raw_view = raw.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("demosaic"),
            layout: &pipelines.demosaic.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&raw_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ubuf.as_entire_binding(),
                },
            ],
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("upload"),
        });
        run_pass(
            &mut encoder,
            "demosaic",
            &level_view(0),
            &pipelines.demosaic,
            &bind,
        );
        for level in 1..mip_levels {
            let src = level_view(level - 1);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("downsample"),
                layout: &pipelines.downsample.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&src),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&pipelines.linear_sampler),
                    },
                ],
            });
            run_pass(
                &mut encoder,
                "downsample",
                &level_view(level),
                &pipelines.downsample,
                &bind,
            );
        }
        queue.submit([encoder.finish()]);
        // The raw texture is dropped here; wgpu keeps it alive until the GPU is done with it.

        let preview_binding = DevelopBinding::new(device, pipelines, &base);

        Ok(Self {
            width: w,
            height: h,
            orientation: frame.orientation,
            mip_levels,
            base,
            preview_binding,
        })
    }

    /// Size of the upright image.
    pub fn display_size(&self) -> (u32, u32) {
        if self.orientation.swaps_axes() {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// GPU memory held by this image, in bytes (half-float RGBA plus mips).
    pub fn gpu_bytes(&self) -> u64 {
        (self.width as u64 * self.height as u64 * 8) * 4 / 3
    }
}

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

    /// Run the once-per-photo GPU passes.
    pub fn load(&self, frame: &RawFrame) -> Result<GpuImage, GpuError> {
        GpuImage::upload(&self.device, &self.queue, &self.pipelines, frame)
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
        let recreate = target.as_ref().is_none_or(|t| (t.width(), t.height()) != size);
        if recreate {
            *target = Some(create_output_texture(&self.device, size.0, size.1));
        }
        let tex = target.as_ref().expect("created above");
        self.pipelines
            .render(&self.device, &self.queue, image, params, tex);
        recreate
    }

    /// Render at full resolution and return tightly packed RGBA8 sRGB pixels.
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

    /// Wait until all submitted GPU work has finished (benchmarks and tests).
    pub fn wait_idle(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }
}

#[cfg(test)]
mod tests;
