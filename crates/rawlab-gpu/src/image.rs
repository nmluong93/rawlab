//! A photo on the GPU: the once-per-photo upload, demosaic and mip chain.

use rawlab_core::{Orientation, RawFrame};
use wgpu::util::DeviceExt;

use crate::pipelines::{Pipelines, run_pass};
use crate::uniforms::{DemosaicUniform, DevelopUniform};
use crate::{BASE_FORMAT, GpuError};

/// A photo living on the GPU: demosaiced linear camera RGB with a full mip chain.
pub struct GpuImage {
    width: u32,
    height: u32,
    pub(crate) orientation: Orientation,
    pub(crate) mip_levels: u32,
    pub(crate) base: wgpu::Texture,
    /// Uniform buffer and bind group for preview renders, reused for every slider change.
    pub(crate) preview_binding: DevelopBinding,
}

/// A develop uniform buffer and the bind group that reads it with an image's base texture.
/// Updated in place with `queue.write_buffer`, so a render allocates nothing on the GPU.
pub(crate) struct DevelopBinding {
    pub(crate) uniform: wgpu::Buffer,
    pub(crate) bind: wgpu::BindGroup,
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
    pub(crate) fn with_contents(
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
    pub(crate) fn upload(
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
