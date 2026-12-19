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

/// The instance a [`Headless`] device comes from. This crate's own tests leave out Vulkan
/// debug names, which debug builds turn on: the Vulkan loader on Linux CI crashes in
/// `vkSetDebugUtilsObjectNameEXT` while another test creates or destroys its instance, which
/// plain `cargo test` does (one process, many tests).
fn instance_descriptor() -> wgpu::InstanceDescriptor {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle().with_env();
    if cfg!(test) {
        desc.flags.remove(wgpu::InstanceFlags::DEBUG);
    }
    desc
}

/// A device and queue created without a window, for export tools, benchmarks and tests.
pub(crate) struct Headless {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
}

impl Headless {
    pub(crate) fn new() -> Result<Self, GpuError> {
        pollster::block_on(async {
            let instance = wgpu::Instance::new(instance_descriptor());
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

#[cfg(test)]
mod tests {
    #[test]
    fn test_devices_skip_vulkan_debug_names() {
        assert!(
            !super::instance_descriptor()
                .flags
                .contains(wgpu::InstanceFlags::DEBUG)
        );
    }
}
