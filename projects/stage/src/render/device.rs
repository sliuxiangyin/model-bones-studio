//! 设备与队列创建。宿主只建一个设备，渲染层接受它，不按模型或目标另建。

use anyhow::{Context, Result};

/// 适配器与后端的可读描述，用于报告与诊断。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendInfo {
    pub name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    /// 软件后端（CPU 渲染）。结果必须标明，不能当作硬件渲染结果。
    pub software: bool,
}

/// 一个 wgpu 设备及其默认队列。
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: BackendInfo,
    /// 本设备申请到的单张纹理边长上限，用于尺寸校验。
    pub max_texture_dimension_2d: u32,
}

/// 请求适配器并创建设备；没有可用设备时返回带诊断的错误，不伪造结果。
pub fn create_context() -> Result<GpuContext> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .context("没有可用的 wgpu 适配器：请确认显卡驱动与 Vulkan/DX12 后端可用")?;
    let info = describe(&adapter.get_info());

    let caps = adapter.limits();
    let limits = wgpu::Limits {
        max_texture_dimension_2d: caps.max_texture_dimension_2d,
        ..wgpu::Limits::downlevel_defaults()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("stage-device"),
        required_limits: limits.clone(),
        ..Default::default()
    }))
    .context("创建 wgpu 设备失败")?;

    Ok(GpuContext {
        instance,
        adapter,
        device,
        queue,
        info,
        max_texture_dimension_2d: limits.max_texture_dimension_2d,
    })
}

/// 把适配器信息转成可打印的描述，并标出软件后端。
fn describe(info: &wgpu::AdapterInfo) -> BackendInfo {
    BackendInfo {
        name: info.name.clone(),
        backend: format!("{:?}", info.backend),
        device_type: format!("{:?}", info.device_type),
        driver: info.driver_info.clone(),
        software: matches!(info.device_type, wgpu::DeviceType::Cpu),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_software_adapter() {
        let info = wgpu::AdapterInfo {
            name: "llvmpipe".into(),
            device_type: wgpu::DeviceType::Cpu,
            backend: wgpu::Backend::Vulkan,
            driver_info: "llvmpipe 1.0".into(),
            ..wgpu::AdapterInfo::new(wgpu::DeviceType::Cpu, wgpu::Backend::Vulkan)
        };
        let described = describe(&info);
        assert!(described.software);
        assert_eq!(described.name, "llvmpipe");
        assert_eq!(described.backend, "Vulkan");
        assert_eq!(described.device_type, "Cpu");
    }

    #[test]
    fn describes_hardware_adapter() {
        let info = wgpu::AdapterInfo {
            name: "Test GPU".into(),
            device_type: wgpu::DeviceType::DiscreteGpu,
            backend: wgpu::Backend::Dx12,
            driver_info: "1.2.3".into(),
            ..wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Dx12)
        };
        assert!(!describe(&info).software);
    }
}
