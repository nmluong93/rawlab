//! Compiled shaders, the full-screen pass helper, and the per-change develop render.

use rawlab_core::develop::geometry;
use rawlab_core::{DevelopParams, ViewOptions};

use crate::guides::{CLARITY_GUIDE_FORMAT, Guides, TEXTURE_GUIDE_FORMAT, guide_texture};
use crate::image::{DevelopBinding, GpuImage};
use crate::uniforms::{DevelopUniform, profile_rows, storage_rows};
use crate::{BASE_FORMAT, OUTPUT_FORMAT};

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
    fullscreen_pipeline_at(device, label, module, "fs_main", format)
}

fn fullscreen_pipeline_at(
    device: &wgpu::Device,
    label: &str,
    module: &wgpu::ShaderModule,
    entry_point: &str,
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
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) fn run_pass(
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
pub(crate) struct Pipelines {
    pub(crate) demosaic: wgpu::RenderPipeline,
    pub(crate) downsample: wgpu::RenderPipeline,
    pub(crate) develop: wgpu::RenderPipeline,
    /// The develop pass writing 16 bits per channel (packed in [`OUTPUT16_FORMAT`]), for
    /// 16-bit TIFF export.
    pub(crate) develop16: wgpu::RenderPipeline,
    pub(crate) linear_sampler: wgpu::Sampler,
    pub(crate) trilinear_sampler: wgpu::Sampler,
    pub(crate) extract_clarity: wgpu::RenderPipeline,
    pub(crate) extract_texture: wgpu::RenderPipeline,
    pub(crate) blur_clarity: wgpu::RenderPipeline,
    pub(crate) blur_texture: wgpu::RenderPipeline,
    pub(crate) blur_tone: wgpu::RenderPipeline,
    /// 1x1 stand-ins bound while a photo's guides are not built yet. The develop shader only
    /// reads the guides when the local stage is on, so their contents never matter.
    pub(crate) placeholder_guides: Guides,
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
pub(crate) const MAX_PREVIEWS_IN_FLIGHT: usize = 2;

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let demosaic = shader(device, "demosaic", include_str!("shaders/demosaic.wgsl"));
        let downsample = shader(device, "downsample", include_str!("shaders/downsample.wgsl"));
        let develop = shader(
            device,
            "develop",
            concat!(
                include_str!("shaders/develop.wgsl"),
                "\n",
                include_str!("shaders/profile.wgsl"),
                "\n",
                include_str!("shaders/color_grade.wgsl"),
                "\n",
                include_str!("shaders/effects.wgsl")
            ),
        );
        let extract = shader(
            device,
            "guide extract",
            include_str!("shaders/guide_extract.wgsl"),
        );
        let blur = shader(device, "guide blur", include_str!("shaders/guide_blur.wgsl"));
        let bilateral = shader(
            device,
            "guide bilateral",
            include_str!("shaders/guide_bilateral.wgsl"),
        );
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
            develop16: fullscreen_pipeline_at(
                device,
                "develop 16-bit",
                &develop,
                "fs_main16",
                OUTPUT16_FORMAT,
            ),
            linear_sampler: sampler("linear", wgpu::MipmapFilterMode::Nearest),
            trilinear_sampler: sampler("trilinear", wgpu::MipmapFilterMode::Linear),
            extract_clarity: fullscreen_pipeline(device, "extract clarity", &extract, CLARITY_GUIDE_FORMAT),
            extract_texture: fullscreen_pipeline(device, "extract texture", &extract, TEXTURE_GUIDE_FORMAT),
            blur_clarity: fullscreen_pipeline(device, "blur clarity", &blur, CLARITY_GUIDE_FORMAT),
            blur_texture: fullscreen_pipeline(device, "blur texture", &blur, TEXTURE_GUIDE_FORMAT),
            blur_tone: fullscreen_pipeline(device, "blur tone", &bilateral, TEXTURE_GUIDE_FORMAT),
            placeholder_guides: Guides {
                clarity: guide_texture(device, "placeholder clarity guide", (1, 1), CLARITY_GUIDE_FORMAT),
                texture: guide_texture(device, "placeholder texture guide", (1, 1), TEXTURE_GUIDE_FORMAT),
                tone: guide_texture(device, "placeholder tone guide", (1, 1), TEXTURE_GUIDE_FORMAT),
                chroma: guide_texture(device, "placeholder chroma guide", (1, 1), CLARITY_GUIDE_FORMAT),
            },
            previews_in_flight: Default::default(),
        }
    }

    /// Render a developed view of `image` into `target` (an [`OUTPUT_FORMAT`] texture).
    /// The target's size decides the resolution; smaller targets read a smaller mip level.
    #[cfg(test)]
    pub(crate) fn render(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        target: &wgpu::Texture,
    ) -> wgpu::SubmissionIndex {
        self.render_view(device, queue, image, params, &ViewOptions::default(), target)
    }

    /// [`Self::render`] of the part `view.window` of the picture, with the preview's overlays.
    pub(crate) fn render_view(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        view: &ViewOptions,
        target: &wgpu::Texture,
    ) -> wgpu::SubmissionIndex {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("develop"),
        });
        let binding = image.preview_binding(device, queue, self, params);
        let uniform = Self::develop_uniform(image, params, view, target);
        queue.write_buffer(&binding.uniform, 0, bytemuck::bytes_of(&uniform));
        let rows = storage_rows(params);
        if !rows.is_empty() {
            // The recipe keeps at most MAX_DABS dabs and MAX_SPOTS spots, which the buffer holds.
            queue.write_buffer(&binding.dabs, 0, bytemuck::cast_slice(&rows));
        }
        let rows = profile_rows(&params.profile);
        if !rows.is_empty() {
            queue.write_buffer(&binding.profile, 0, bytemuck::cast_slice(&rows));
        }
        self.encode_pass(&mut encoder, binding, target);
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
    pub(crate) fn previews_in_flight(&self) -> usize {
        self.previews_in_flight.lock().map(|q| q.len()).unwrap_or(0)
    }

    /// Develop parameters for rendering the part `view.window` of `image` into `target`. The
    /// target's size picks the mip level to read: how many photo pixels one target pixel spans.
    pub(crate) fn develop_uniform(
        image: &GpuImage,
        params: &DevelopParams,
        view: &ViewOptions,
        target: &wgpu::Texture,
    ) -> DevelopUniform {
        let to_display = geometry::compose(&params.geometry, &geometry::window(view.window));
        let scale = geometry::pixel_footprint(
            &to_display,
            image.display_size(),
            (target.width(), target.height()),
        );
        let lod = scale.max(1.0).log2().min((image.mip_levels - 1) as f32);
        DevelopUniform::new(params, image.orientation, lod, &to_display, view.show_clipping)
    }

    /// Encode the develop pass into `target` with `binding`. The pipeline follows the target's
    /// format: [`OUTPUT_FORMAT`] or [`OUTPUT16_FORMAT`].
    pub(crate) fn encode_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        binding: &DevelopBinding,
        target: &wgpu::Texture,
    ) {
        let view = target.create_view(&Default::default());
        run_pass(
            encoder,
            "develop",
            &view,
            self.develop_for(target.format()),
            &binding.bind,
        );
    }

    /// The develop pipeline that renders into `format`.
    pub(crate) fn develop_for(&self, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        if format == OUTPUT16_FORMAT {
            &self.develop16
        } else {
            &self.develop
        }
    }
}

/// The 16-bit export target: two 16-bit channels in each 32-bit component (`fs_main16`).
pub(crate) const OUTPUT16_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Uint;

/// Create a texture that [`Pipelines::render`] can draw into and the UI can display.
pub(crate) fn create_output_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    create_target(device, width, height, OUTPUT_FORMAT)
}

/// A develop render target of `format` ([`OUTPUT_FORMAT`] or [`OUTPUT16_FORMAT`]).
pub(crate) fn create_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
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
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}
