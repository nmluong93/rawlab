//! Full-resolution render for export, read back to the CPU.

use crate::GpuError;
use crate::image::{DevelopBinding, GpuImage};
use crate::pipelines::{Pipelines, create_output_texture};
use crate::uniforms::profile_rows;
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
        let uniform = Self::develop_uniform(image, params, &ViewOptions::default(), &target);
        let guides = image.guides_for(device, queue, self, params);
        let profile = params
            .profile
            .table
            .as_deref()
            .map(profile_rows)
            .unwrap_or_default();
        let binding = DevelopBinding::with_contents(
            device,
            self,
            &image.base,
            guides,
            &uniform,
            &params.masks.dabs,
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
pub(crate) const EXPORT_ATTEMPTS: usize = 3;

/// The develop shader writes alpha 1 to every pixel, so a readback with any other alpha did
/// not get the finished render. If the shader ever writes other alpha values, this check must
/// change with it; `develop_output_is_opaque` fails first to point here. On macOS CI's virtual GPU, an export rendered while another
/// thread kept submitting previews now and then read back all zeros, as if the readback had
/// been mapped before the GPU wrote it. The cause is outside rawlab (not proven which layer);
/// this check makes sure such a result is never written to a file. Tracked in issue 8.
pub(crate) fn readback_is_complete(rgba: &[u8]) -> bool {
    rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
}

/// Run `render` until it returns a complete image, at most [`EXPORT_ATTEMPTS`] times.
pub(crate) fn retry_incomplete(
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
