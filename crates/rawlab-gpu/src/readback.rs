//! Full-resolution render for export, read back to the CPU at 8 or 16 bits per channel.

use crate::GpuError;
use crate::OUTPUT_FORMAT;
use crate::image::{DevelopBinding, GpuImage};
use crate::pipelines::{OUTPUT16_FORMAT, Pipelines, create_target, run_pass};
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
            self.render_once(
                device,
                queue,
                image,
                params,
                size,
                self.develop16(device),
                READBACK_BAND_BYTES,
            )
        })
    }

    /// [`Self::render_rgba16`] read back in bands of at most `band_bytes` (tests).
    #[cfg(test)]
    pub(crate) fn render_rgba16_in_bands(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        band_bytes: u64,
    ) -> Result<(u32, u32, Vec<u16>), GpuError> {
        let size = params.output_size;
        self.render_once(
            device,
            queue,
            image,
            params,
            size,
            self.develop16(device),
            band_bytes,
        )
    }

    fn render_rgba_once(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
    ) -> Result<(u32, u32, Vec<u8>), GpuError> {
        self.render_once(
            device,
            queue,
            image,
            params,
            size,
            &self.develop,
            READBACK_BAND_BYTES,
        )
    }

    /// Render once with `pipeline` (8-bit or 16-bit develop) and read the pixels back in
    /// bands of rows, so no buffer exceeds the device's buffer limit (a 61 MP photo at 16 bits
    /// is about 490 MB) and the CPU-visible copy stays small.
    #[allow(clippy::too_many_arguments)]
    fn render_once<T: Channel>(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &GpuImage,
        params: &DevelopParams,
        size: (u32, u32),
        pipeline: &wgpu::RenderPipeline,
        band_bytes: u64,
    ) -> Result<(u32, u32, Vec<T>), GpuError> {
        let (w, h) = (size.0.max(1), size.1.max(1));
        let max = device.limits().max_texture_dimension_2d;
        if w > max || h > max {
            return Err(GpuError::TooLarge(w, h, max));
        }
        let format = T::FORMAT;
        let target = create_target(device, w, h, format);
        let pixel = format.block_copy_size(None).expect("a color format") as u64;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64;
        let padded_row = (w as u64 * pixel).div_ceil(align) * align;
        let rows = band_rows(padded_row, h, device.limits().max_buffer_size.min(band_bytes))
            .ok_or(GpuError::TooLarge(w, h, max))?;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("export readback"),
            size: padded_row * rows as u64,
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
            pipeline,
            &image.base,
            guides,
            &uniform,
            &storage_rows(params),
            &profile,
        );
        let view = target.create_view(&Default::default());
        run_pass(&mut encoder, "develop", &view, pipeline, &binding.bind);

        let row_bytes = (w as u64 * pixel) as usize;
        let mut out: Vec<T> = Vec::with_capacity(w as usize * h as usize * 4);
        let mut y = 0;
        let mut encoder = Some(encoder);
        while y < h {
            let band = rows.min(h - y);
            // The first band's copy rides in the render's submission.
            let mut enc = encoder.take().unwrap_or_else(|| {
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("export readback band"),
                })
            });
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_row as u32),
                        rows_per_image: Some(band),
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: band,
                    depth_or_array_layers: 1,
                },
            );
            queue.submit([enc.finish()]);
            let slice = readback.slice(..padded_row * band as u64);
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
            for row in data.chunks_exact(padded_row as usize) {
                T::extend_from_le(&mut out, &row[..row_bytes]);
            }
            drop(data);
            readback.unmap();
            y += band;
        }
        Ok((w, h, out))
    }
}

/// Largest readback band, in bytes: big enough that a 24 MP export takes a few copies.
const READBACK_BAND_BYTES: u64 = 64 * 1024 * 1024;

/// Rows per readback band for rows of `padded_row` bytes, so one band fits in `max_bytes`;
/// `None` when not even one row fits.
pub(crate) fn band_rows(padded_row: u64, height: u32, max_bytes: u64) -> Option<u32> {
    let rows = max_bytes / padded_row.max(1);
    (rows > 0).then(|| rows.min(height.max(1) as u64) as u32)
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
    /// The render target the develop pass writes these channels into.
    const FORMAT: wgpu::TextureFormat;
    /// Append the channels in `bytes`, one row of the target as copied.
    fn extend_from_le(out: &mut Vec<Self>, bytes: &[u8]);
}

impl Channel for u8 {
    const OPAQUE: Self = 255;
    const FORMAT: wgpu::TextureFormat = OUTPUT_FORMAT;
    fn extend_from_le(out: &mut Vec<Self>, bytes: &[u8]) {
        out.extend_from_slice(bytes);
    }
}

impl Channel for u16 {
    const OPAQUE: Self = u16::MAX;
    const FORMAT: wgpu::TextureFormat = OUTPUT16_FORMAT;
    /// Each pixel is red | green << 16, blue | alpha << 16 as little-endian u32s, which is
    /// RGBA as little-endian u16s.
    fn extend_from_le(out: &mut Vec<Self>, bytes: &[u8]) {
        out.extend(bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)));
    }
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
