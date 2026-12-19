//! Guide images for Texture, Clarity, Dehaze, local Highlights and Shadows and two-scale
//! color noise reduction (see
//! `rawlab_core::local`): built once per photo on first use, from the base image, with an
//! extract pass and a separable blur (Gaussian, or bilateral for the tone guide).

use rawlab_core::{DevelopParams, local};
use wgpu::util::DeviceExt;

use crate::image::{DevelopBinding, GpuImage};
use crate::pipelines::{Pipelines, run_pass};
use crate::uniforms::{BilateralUniform, BlurUniform, ExtractUniform};

/// Clarity guide: log2 luminance and dark channel. Texture and tone guides: log2 luminance.
/// 32-bit, read with `textureLoad` and filtered by hand, so no filtering support is needed.
pub(crate) const CLARITY_GUIDE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Float;
pub(crate) const TEXTURE_GUIDE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// The guides for Texture, Clarity, Dehaze and local Highlights and Shadows (see
/// `rawlab_core::local`).
pub(crate) struct Guides {
    pub(crate) clarity: wgpu::Texture,
    pub(crate) texture: wgpu::Texture,
    pub(crate) tone: wgpu::Texture,
    /// Red and blue over luminance, for two-scale color noise reduction (process version 6).
    pub(crate) chroma: wgpu::Texture,
}

/// What the extract pass writes (`ExtractUniform::info` w).
#[derive(Clone, Copy)]
enum ExtractMode {
    /// Log luminance and the dark channel (one-channel targets keep the luminance).
    Luminance = 0,
    /// Red and blue over luminance.
    Chroma = 1,
}

/// How a guide is blurred after the extract pass.
enum GuideBlur<'a> {
    Gaussian(&'a wgpu::RenderPipeline),
    /// Edge-aware, with the range sigma in stops.
    Bilateral(&'a wgpu::RenderPipeline, f32),
}

pub(crate) struct LocalTextures {
    pub(crate) guides: Guides,
    pub(crate) preview_binding: DevelopBinding,
}

/// Most Gaussian weights a blur pass takes (radius 63).
const MAX_BLUR_WEIGHTS: usize = 64;

pub(crate) fn guide_texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn bind_texture_and_uniform(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    view: &wgpu::TextureView,
    contents: &[u8],
) -> wgpu::BindGroup {
    let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("guide params"),
        contents,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("guide"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: buf.as_entire_binding(),
            },
        ],
    })
}

/// Encode the passes that build one guide: extract into a scratch texture, blur across into
/// the guide, blur down back into the scratch, which becomes the guide. Returns the guide.
#[allow(clippy::too_many_arguments)]
fn encode_guide(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    base: &wgpu::Texture,
    src_size: (u32, u32),
    block: u32,
    wb: [f32; 3],
    sigma: f32,
    extract: &wgpu::RenderPipeline,
    mode: ExtractMode,
    blur: GuideBlur,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    let size = local::guide_size(src_size.0, src_size.1, block);
    let a = guide_texture(device, "guide", size, format);
    let b = guide_texture(device, "guide scratch", size, format);
    let (av, bv) = (
        a.create_view(&Default::default()),
        b.create_view(&Default::default()),
    );
    let base_view = base.create_view(&wgpu::TextureViewDescriptor {
        base_mip_level: 0,
        mip_level_count: Some(1),
        ..Default::default()
    });
    let ex = ExtractUniform {
        info: [block, src_size.0, src_size.1, mode as u32],
        wb: [wb[0], wb[1], wb[2], 0.0],
    };
    let bind = bind_texture_and_uniform(device, extract, &base_view, bytemuck::bytes_of(&ex));
    run_pass(encoder, "guide extract", &av, extract, &bind);

    let weights = local::gaussian_weights(sigma);
    let weights = &weights[..weights.len().min(MAX_BLUR_WEIGHTS)];
    let mut packed = [[0.0f32; 4]; 16];
    for (i, w) in weights.iter().enumerate() {
        packed[i / 4][i % 4] = *w;
    }
    let radius = weights.len() as i32 - 1;
    for (dir, src, dst) in [([1, 0], &av, &bv), ([0, 1], &bv, &av)] {
        let info = [dir[0], dir[1], radius, 0];
        let (pipeline, bind) = match blur {
            GuideBlur::Gaussian(pipeline) => {
                let u = BlurUniform {
                    info,
                    weights: packed,
                };
                (
                    pipeline,
                    bind_texture_and_uniform(device, pipeline, src, bytemuck::bytes_of(&u)),
                )
            }
            GuideBlur::Bilateral(pipeline, range) => {
                let u = BilateralUniform {
                    info,
                    range: [1.0 / (2.0 * range * range), 0.0, 0.0, 0.0],
                    weights: packed,
                };
                (
                    pipeline,
                    bind_texture_and_uniform(device, pipeline, src, bytemuck::bytes_of(&u)),
                )
            }
        };
        run_pass(encoder, "guide blur", dst, pipeline, &bind);
    }
    a
}

impl GpuImage {
    /// The guides, built on first call. Several threads may ask at once; one builds.
    pub(crate) fn local_textures(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &Pipelines,
    ) -> &LocalTextures {
        self.local.get_or_init(|| {
            let guides = self.build_guides(device, queue, pipelines);
            let preview_binding = DevelopBinding::new(device, pipelines, &self.base, &guides);
            LocalTextures {
                guides,
                preview_binding,
            }
        })
    }

    /// The guides a render with `params` should bind: the real ones (built now if needed) when
    /// the render reads them (`DevelopParams::needs_guides`), the placeholders otherwise.
    pub(crate) fn guides_for<'a>(
        &'a self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &'a Pipelines,
        params: &DevelopParams,
    ) -> &'a Guides {
        if params.needs_guides() {
            &self.local_textures(device, queue, pipelines).guides
        } else {
            &pipelines.placeholder_guides
        }
    }

    pub(crate) fn preview_binding<'a>(
        &'a self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipelines: &Pipelines,
        params: &DevelopParams,
    ) -> &'a DevelopBinding {
        if params.needs_guides() {
            &self.local_textures(device, queue, pipelines).preview_binding
        } else {
            &self.preview_binding
        }
    }

    /// Whether the guides have been built.
    pub fn has_guides(&self) -> bool {
        self.local.get().is_some()
    }

    /// Build the guides from the base image.
    fn build_guides(&self, device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Pipelines) -> Guides {
        let (w, h) = (self.width, self.height);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("guides"),
        });
        let (clarity_block, texture_block) = local::guide_blocks(w, h);
        let (cw, ch) = local::guide_size(w, h, clarity_block);
        let clarity = encode_guide(
            device,
            &mut encoder,
            &self.base,
            (w, h),
            clarity_block,
            self.as_shot_wb,
            local::clarity_sigma(cw, ch),
            &pipelines.extract_clarity,
            ExtractMode::Luminance,
            GuideBlur::Gaussian(&pipelines.blur_clarity),
            CLARITY_GUIDE_FORMAT,
        );
        // The tone guide starts from the clarity guide's log luminance (same blocks), which
        // the one-channel extract writes.
        let tone = encode_guide(
            device,
            &mut encoder,
            &self.base,
            (w, h),
            clarity_block,
            self.as_shot_wb,
            local::tone_sigma(cw, ch),
            &pipelines.extract_texture,
            ExtractMode::Luminance,
            GuideBlur::Bilateral(&pipelines.blur_tone, local::TONE_RANGE),
            TEXTURE_GUIDE_FORMAT,
        );
        let texture = encode_guide(
            device,
            &mut encoder,
            &self.base,
            (w, h),
            texture_block,
            self.as_shot_wb,
            local::texture_sigma(),
            &pipelines.extract_texture,
            ExtractMode::Luminance,
            GuideBlur::Gaussian(&pipelines.blur_texture),
            TEXTURE_GUIDE_FORMAT,
        );
        // Two channels like the clarity guide, so it shares its pipelines.
        let chroma = encode_guide(
            device,
            &mut encoder,
            &self.base,
            (w, h),
            local::chroma_block(w, h),
            self.as_shot_wb,
            local::chroma_sigma(),
            &pipelines.extract_clarity,
            ExtractMode::Chroma,
            GuideBlur::Gaussian(&pipelines.blur_clarity),
            CLARITY_GUIDE_FORMAT,
        );
        queue.submit([encoder.finish()]);
        Guides {
            clarity,
            texture,
            tone,
            chroma,
        }
    }
}
