//! A photo on the GPU: the once-per-photo upload, demosaic and mip chain.

use rawlab_core::develop::{Demosaic, PROFILE_MAX_ENTRIES, demosaic_gains};
use rawlab_core::recipe::{MAX_DABS, MAX_SPOTS};
use rawlab_core::{Orientation, RawFrame, SensorLayout};
use wgpu::util::DeviceExt;

use crate::guides::{Guides, LocalTextures};
use crate::pipelines::{Pipelines, run_pass};
use crate::uniforms::{DemosaicUniform, DevelopUniform};
use crate::{BASE_FORMAT, GpuError};

/// A photo living on the GPU: demosaiced linear camera RGB with a full mip chain.
pub struct GpuImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) orientation: Orientation,
    pub(crate) mip_levels: u32,
    /// Demosaiced linear camera RGB with its mip chain.
    pub(crate) base: wgpu::Texture,
    /// How `base` was demosaiced (it follows the recipe's process version).
    pub(crate) demosaic: Demosaic,
    /// As-shot white balance, needed to build the guides.
    pub(crate) as_shot_wb: [f32; 3],
    /// Preview binding with placeholder guides, for recipes without Texture, Clarity or Dehaze.
    /// Reused for every slider change.
    pub(crate) preview_binding: DevelopBinding,
    /// The real guides and their preview binding, built the first time a recipe uses Texture,
    /// Clarity or Dehaze. Photos that never use them pay no open time or memory for them.
    pub(crate) local: std::sync::OnceLock<LocalTextures>,
}

/// A develop uniform buffer and the bind group that reads it with an image's textures.
/// Updated in place with `queue.write_buffer`, so a render allocates nothing on the GPU.
pub(crate) struct DevelopBinding {
    pub(crate) uniform: wgpu::Buffer,
    /// Brush dabs of the masks, then the spots, [`DAB_ROWS`] 16-byte rows each, room for
    /// `MAX_DABS` and `MAX_SPOTS`.
    pub(crate) dabs: wgpu::Buffer,
    /// The camera profile's lookup table, room for `PROFILE_MAX_ENTRIES` rows.
    pub(crate) profile: wgpu::Buffer,
    pub(crate) bind: wgpu::BindGroup,
}

/// 16-byte rows per brush dab in the dab buffer.
pub(crate) const DAB_ROWS: u64 = 2;

impl DevelopBinding {
    pub(crate) fn new(
        device: &wgpu::Device,
        pipelines: &Pipelines,
        base: &wgpu::Texture,
        guides: &Guides,
    ) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("develop params"),
            size: std::mem::size_of::<DevelopUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dabs = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mask dabs"),
            size: (MAX_DABS + MAX_SPOTS) as u64 * DAB_ROWS * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let profile = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("profile table"),
            size: PROFILE_MAX_ENTRIES as u64 * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self::from_buffers(
            device,
            pipelines,
            &pipelines.develop,
            base,
            guides,
            uniform,
            dabs,
            profile,
        )
    }

    /// A binding whose buffer already holds `contents`, with no staged write to wait for.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn with_contents(
        device: &wgpu::Device,
        pipelines: &Pipelines,
        pipeline: &wgpu::RenderPipeline,
        base: &wgpu::Texture,
        guides: &Guides,
        contents: &DevelopUniform,
        dab_rows: &[[[f32; 4]; 2]],
        profile_rows: &[[f32; 4]],
    ) -> Self {
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("develop params (export)"),
            contents: bytemuck::bytes_of(contents),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        // A storage buffer may not be empty: one unused dab when there are none.
        let empty = [[[0.0f32; 4]; 2]];
        let dabs = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("mask dabs (export)"),
            contents: bytemuck::cast_slice(if dab_rows.is_empty() { &empty } else { dab_rows }),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let no_profile = [[0.0f32; 4]];
        let profile = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("profile table (export)"),
            contents: bytemuck::cast_slice(if profile_rows.is_empty() {
                &no_profile
            } else {
                profile_rows
            }),
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self::from_buffers(device, pipelines, pipeline, base, guides, uniform, dabs, profile)
    }

    /// The bind group for `pipeline` (the 8-bit or 16-bit develop pass: each has its own
    /// bind group layout).
    #[allow(clippy::too_many_arguments)]
    fn from_buffers(
        device: &wgpu::Device,
        pipelines: &Pipelines,
        pipeline: &wgpu::RenderPipeline,
        base: &wgpu::Texture,
        guides: &Guides,
        uniform: wgpu::Buffer,
        dabs: wgpu::Buffer,
        profile: wgpu::Buffer,
    ) -> Self {
        let base_view = base.create_view(&Default::default());
        let clarity_view = guides.clarity.create_view(&Default::default());
        let texture_view = guides.texture.create_view(&Default::default());
        let tone_view = guides.tone.create_view(&Default::default());
        let chroma_view = guides.chroma.create_view(&Default::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("develop"),
            layout: &pipeline.get_bind_group_layout(0),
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
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&clarity_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: dabs.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: profile.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&tone_view),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(&chroma_view),
                },
            ],
        });
        Self {
            uniform,
            dabs,
            profile,
            bind,
        }
    }
}

/// The demosaic shader's mode for an RGB frame (a linear DNG): normalize only. Modes 0 and 1
/// are [`Demosaic::shader_mode`].
const RGB_MODE: u32 = 2;

impl GpuImage {
    /// Upload sensor data and run the once-per-photo passes (demosaic, mip chain).
    pub(crate) fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &Pipelines,
        frame: &RawFrame,
        demosaic: Demosaic,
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

        // A Bayer mosaic is one sample per pixel. A linear DNG has three, padded to four
        // because GPUs have no three-channel 16-bit texture format.
        let rgb = frame.layout == SensorLayout::Rgb;
        let padded: Vec<u16>;
        let (format, samples): (_, &[u16]) = if rgb {
            padded = frame
                .data
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|&[r, g, b]| [r, g, b, 0])
                .collect();
            (wgpu::TextureFormat::Rgba16Uint, &padded)
        } else {
            (wgpu::TextureFormat::R16Uint, &frame.data)
        };
        let raw = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("raw sensor data"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(samples),
        );

        let mip_levels = 32 - w.max(h).leading_zeros();
        let base = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("base image"),
            size,
            mip_level_count: mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: BASE_FORMAT,
            // COPY_SRC: the white balance eyedropper reads a few pixels back.
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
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
            info: [
                frame.white,
                w as f32,
                h as f32,
                if rgb { RGB_MODE } else { demosaic.shader_mode() } as f32,
            ],
            gains: {
                let g = demosaic_gains(frame);
                [g[0], g[1], g[2], 0.0]
            },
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

        let preview_binding = DevelopBinding::new(device, pipelines, &base, &pipelines.placeholder_guides);

        Ok(Self {
            width: w,
            height: h,
            orientation: frame.orientation,
            mip_levels,
            base,
            demosaic,
            as_shot_wb: frame.as_shot_wb,
            preview_binding,
            local: std::sync::OnceLock::new(),
        })
    }

    /// How this photo was demosaiced. A recipe whose process version asks for another one
    /// needs the photo loaded again.
    pub fn demosaic(&self) -> Demosaic {
        self.demosaic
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
        let size = |t: &wgpu::Texture, bytes: u64| t.width() as u64 * t.height() as u64 * bytes;
        // Base with its mip chain (a third more), then the guides once they are built.
        let guides = self.local.get().map_or(0, |l| {
            size(&l.guides.clarity, 8) + size(&l.guides.texture, 4) + size(&l.guides.tone, 4)
        });
        size(&self.base, 8) * 4 / 3 + guides
    }
}
