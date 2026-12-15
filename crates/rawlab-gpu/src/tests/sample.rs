//! The eyedropper's readback of the base image against its CPU twin.

use rawlab_core::develop::{Demosaic, demosaic_bilinear, sample_block};
use rawlab_core::synthetic::gradient_frame;

use super::gpu;
use crate::image::GpuImage;
use crate::sample::sample_camera_rgb;

#[test]
fn eyedropper_sample_matches_cpu() {
    let Some(g) = gpu() else { return };
    let frame = gradient_frame(64, 48);
    let img = GpuImage::upload(&g.h.device, &g.h.queue, &g.p, &frame, Demosaic::Bilinear).unwrap();
    let cpu = demosaic_bilinear(&frame);
    for (uv, half) in [
        ([0.5, 0.5], 4),
        ([0.0, 0.0], 4),
        ([0.97, 0.3], 2),
        ([0.2, 0.8], 0),
    ] {
        let gpu_rgb = sample_camera_rgb(&g.h.device, &g.h.queue, &img, uv, half).unwrap();
        let cpu_rgb = sample_block(&cpu, (frame.width, frame.height), uv, half);
        for c in 0..3 {
            assert!(
                (gpu_rgb[c] - cpu_rgb[c]).abs() < 2e-3,
                "{uv:?} half {half}: gpu {gpu_rgb:?} cpu {cpu_rgb:?}"
            );
        }
    }
}
