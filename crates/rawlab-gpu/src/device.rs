//! Creating a GPU device: the limits rawlab asks for, and a window-less device.

use crate::GpuError;

/// Device limits rawlab asks for: the adapter's own maximum texture size, so 61 MP files fit.
pub fn required_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let supported = adapter.limits();
    wgpu::Limits {
        max_texture_dimension_2d: supported.max_texture_dimension_2d,
        ..wgpu::Limits::downlevel_defaults().using_resolution(supported.clone())
    }
}

/// A device and queue created without a window, for export tools, benchmarks and tests.
pub(crate) struct Headless {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
}

impl Headless {
    pub(crate) fn new() -> Result<Self, GpuError> {
        pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    ..Default::default()
                })
                .await
                .map_err(|_| GpuError::NoAdapter)?;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("rawlab headless"),
                    required_limits: required_limits(&adapter),
                    ..Default::default()
                })
                .await
                .map_err(|e| GpuError::Device(e.to_string()))?;
            Ok(Self { device, queue })
        })
    }
}
