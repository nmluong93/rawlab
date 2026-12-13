//! Compiled shaders, the full-screen pass helper, and the per-change develop render.

use rawlab_core::DevelopParams;

use crate::image::{DevelopBinding, GpuImage};
use crate::uniforms::DevelopUniform;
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
    pub(crate) linear_sampler: wgpu::Sampler,
    pub(crate) trilinear_sampler: wgpu::Sampler,
}

impl Pipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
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
        }
    }

    /// Render a developed view of `image` into `target` (an [`OUTPUT_FORMAT`] texture).
    /// The target's size decides the resolution; smaller targets read a smaller mip level.
    pub(crate) fn render(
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
        queue.submit([encoder.finish()])
    }

    /// Develop parameters for rendering `image` into `target`. The target's size picks the mip
    /// level to read.
    pub(crate) fn develop_uniform(
        image: &GpuImage,
        params: &DevelopParams,
        target: &wgpu::Texture,
    ) -> DevelopUniform {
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

    pub(crate) fn encode_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        binding: &DevelopBinding,
        target: &wgpu::Texture,
    ) {
        let view = target.create_view(&Default::default());
        run_pass(encoder, "develop", &view, &self.develop, &binding.bind);
    }
}

/// Create a texture that [`Pipelines::render`] can draw into and the UI can display.
pub(crate) fn create_output_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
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
