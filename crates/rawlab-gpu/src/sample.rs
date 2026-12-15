//! Reading a few pixels of a photo's base image back: the white balance eyedropper's sample
//! of camera RGB before white balance. The CPU twin is `rawlab_core::develop::sample_block`.

use rawlab_core::develop::sample_rect;

use crate::GpuError;
use crate::image::GpuImage;

/// Bytes per texel of the half-float RGBA base image.
const TEXEL_BYTES: u32 = 8;

/// Average camera RGB of the block around `uv` (0..1 on the sensor image), `2 * half + 1`
/// pixels a side. Blocks until the GPU has copied it, which takes well under a frame.
pub(crate) fn sample_camera_rgb(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    image: &GpuImage,
    uv: [f32; 2],
    half: u32,
) -> Result<[f32; 3], GpuError> {
    let (x, y, w, h) = sample_rect((image.width, image.height), uv, half);
    let padded_row =
        (w * TEXEL_BYTES).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("eyedropper readback"),
        size: padded_row as u64 * h as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("eyedropper"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &image.base,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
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
    let mut sum = [0.0f64; 3];
    for row in data.chunks_exact(padded_row as usize) {
        for texel in row[..(w * TEXEL_BYTES) as usize]
            .as_chunks::<{ TEXEL_BYTES as usize }>()
            .0
        {
            for (c, s) in sum.iter_mut().enumerate() {
                *s += f16_to_f32(u16::from_le_bytes([texel[2 * c], texel[2 * c + 1]])) as f64;
            }
        }
    }
    drop(data);
    readback.unmap();
    let n = (w * h) as f64;
    Ok(sum.map(|s| (s / n) as f32))
}

/// IEEE half-float bits to f32 (no `half` crate for one conversion).
fn f16_to_f32(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = ((bits >> 10) & 0x1f) as i32;
    let frac = (bits & 0x3ff) as f32;
    match exp {
        0 => sign * frac * 2f32.powi(-24),
        31 if frac == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        e => sign * (1.0 + frac / 1024.0) * 2f32.powi(e - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::f16_to_f32;

    #[test]
    fn half_floats_decode() {
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0x3800), 0.5);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0x0001), 2f32.powi(-24));
        assert_eq!(f16_to_f32(0x7c00), f32::INFINITY);
        assert!(f16_to_f32(0x7e00).is_nan());
    }
}
