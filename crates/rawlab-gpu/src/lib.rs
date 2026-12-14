//! GPU develop pipeline.
//!
//! - [`GpuImage`] upload runs once per photo: sensor data in, demosaiced linear camera RGB out,
//!   kept on the GPU as a half-float texture with a mip chain.
//! - [`Engine::render_preview`] runs on every change: one fused per-pixel pass that writes an
//!   8-bit sRGB texture the UI can show directly, at any size.
//! - [`Engine::render_full_rgba`] runs the same pass at full resolution for export.
//!
//! The public API is [`Engine`], [`GpuImage`], [`GpuError`], [`required_limits`] and
//! [`OUTPUT_FORMAT`]; everything else is crate-private.
//!
//! Modules: `device` (device creation), `uniforms` (layouts shared with WGSL), `pipelines`
//! (shaders and the develop pass), `image` (per-photo upload), `guides` (Texture, Clarity
//! and Dehaze guide images), `readback` (export render), `sample` (eyedropper
//! readback), `engine` (the facade).

mod device;
mod engine;
mod guides;
mod image;
mod pipelines;
mod readback;
mod sample;
mod uniforms;

pub use device::required_limits;
pub use engine::Engine;
pub use image::GpuImage;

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

#[cfg(test)]
mod tests;
