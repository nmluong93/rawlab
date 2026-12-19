//! Full-resolution render for export, read back to the CPU at 8 or 16 bits per channel.

use crate::GpuError;
use crate::OUTPUT_FORMAT;
use crate::image::{DevelopBinding, GpuImage};
use crate::pipelines::{OUTPUT16_FORMAT, Pipelines, create_target};
use crate::uniforms::{profile_rows, storage_rows};
use rawlab_core::{DevelopParams, ViewOptions};

impl Pipelines {
    /// Render the cropped picture at full resolution and read the pixels back as tightly packed RGBA8 (sRGB).
    /// Blocks until the GPU is done, so call it off the UI thread. Safe to run while other
    /// threads render previews of the same image.
    pub fn render_full_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        self.render_rgba(device, queue, image, params, params.output_size)
    }

    /// Render at `size` (for a resized export) and read the pixels back as tightly packed RGBA8.
    /// Downscaling reads the mip chain, like the preview. Blocks like [`Self::render_full_rgba`].
    pub(crate) fn render_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        retry_incomplete(|| self.render_rgba_once(device, queue, image, params, size))
    }

    /// [`Self::render_rgba`] reading back 16 bits per channel (RGBA), for a 16-bit TIFF.
    pub(crate) fn render_rgba16(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u16>), GpuError> {
        retry_incomplete(|| {
            let (w, h, bytes) = self.render_once(device, queue, image, params, size, OUTPUT16_FORMAT)?;
            // Each pixel is red | green << 16, blue | alpha << 16 as little-endian u32s,
            // which is RGBA as little-endian u16s.
            let px = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect();
            Ok((w, h, px))
        })
    }

    fn render_rgba_once(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        self.render_once(device, queue, image, params, size, OUTPUT_FORMAT)
    }

    /// Render once into a target of `format` and read back its tightly packed bytes.
    fn render_once(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        let (w, h) = (size.0.max(1), size.1.max(1));
        let max = device.limits().max_texture_dimension_2d;
        if w > max || h > max {
            return Err(GpuError::TooLarge(w, h, max));
        }
        let target = create_target(device, w, h, format);
        let pixel = format.block_copy_size(None).expect("a color format");
        let padded_row =
            (w * pixel).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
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
        let uniform = Self::develop_uniform(image, params, &ViewOptions::default(), &target);
        let guides = image.guides_for(device, queue, self, params);
        let profile = profile_rows(&params.profile);
        let binding = DevelopBinding::with_contents(
            device,
            self,
            self.develop_for(format),
            &image.base,
            guides,
            &uniform,
            &storage_rows(params),
            &profile,
        );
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
        let mut out = Vec::with_capacity((w * h * pixel) as usize);
        for row in data.chunks_exact(padded_row as usize) {
            out.extend_from_slice(&row[..(w * pixel) as usize]);
        }
        drop(data);
        readback.unmap();
        Ok((w, h, out))
    }
}

/// Times an export render is tried before an incomplete readback becomes an error.
pub(crate) const EXPORT_ATTEMPTS: usize = 3;

/// The develop shader writes alpha 1 to every pixel, so a readback with any other alpha did
/// not get the finished render. If the shader ever writes other alpha values, this check must
/// change with it; `develop_output_is_opaque` fails first to point here. On macOS CI's virtual GPU, an export rendered while another
/// thread kept submitting previews now and then read back all zeros, as if the readback had
/// been mapped before the GPU wrote it. The cause is outside rawlab (not proven which layer);
/// this check makes sure such a result is never written to a file. Tracked in issue 8.
pub(crate) fn readback_is_complete<T: Channel>(rgba: &[T]) -> bool {
    rgba.as_chunks::<4>().0.iter().all(|p| p[3] == T::OPAQUE)
}

/// A channel type of a readback: 8 or 16 bits.
pub(crate) trait Channel: Copy + PartialEq {
    /// The alpha the develop shader writes.
    const OPAQUE: Self;
}

impl Channel for u8 {
    const OPAQUE: Self = 255;
}

impl Channel for u16 {
    const OPAQUE: Self = u16::MAX;
}

/// Run `render` until it returns a complete image, at most [`EXPORT_ATTEMPTS`] times.
pub(crate) fn retry_incomplete<T: Channel>(
    mut render: impl FnMut() -> Result<(u32, u32, Vec<T>), GpuError>,
) -> Result<(u32, u32, Vec<T>), GpuError> {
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
