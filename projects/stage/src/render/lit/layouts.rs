//! 光照路径的绑定组布局与绑定组构造。
//!
//! 帧、每绘制项与阴影通道帧各是一块 uniform；材质是五张贴图加一个采样器；
//! 阴影两张深度数组加比较采样器与环境三张贴图加采样器合并在同一组。
//!
//! 合并后光照路径整帧只用四个绑定组（帧、绘制、材质、光照资源），不超过
//! `max_bind_groups` 的通用下限 4，宿主直接给出的设备也能使用。

use std::num::NonZeroU64;

use super::{env::GpuEnvironment, shadow::ShadowTextures};

/// 光照资源组内阴影部分的绑定号。
pub(super) const SHADOW_BINDINGS: [u32; 3] = [0, 1, 2];
/// 光照资源组内环境部分的绑定号：背景、辐照度、镜面预滤波、采样器。
pub(super) const ENV_BINDINGS: [u32; 4] = [3, 4, 5, 6];

pub(super) fn uniform_layout(
    device: &wgpu::Device,
    label: &str,
    has_dynamic_offset: bool,
    visibility: wgpu::ShaderStages,
    size: u64,
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset,
                min_binding_size: NonZeroU64::new(size),
            },
            count: None,
        }],
    })
}

pub(super) fn uniform_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    size: u64,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("stage-lit-uniform-group"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: NonZeroU64::new(size),
            }),
        }],
    })
}

fn texture_entry(
    binding: u32,
    dimension: wgpu::TextureViewDimension,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32, ty: wgpu::SamplerBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(ty),
        count: None,
    }
}

/// 材质布局：基础色、金属粗糙度、法线、遮蔽、自发光五张贴图加一个采样器。
pub(super) fn material_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let mut entries: Vec<wgpu::BindGroupLayoutEntry> = (0..5)
        .map(|binding| {
            texture_entry(
                binding,
                wgpu::TextureViewDimension::D2,
                wgpu::TextureSampleType::Float { filterable: true },
            )
        })
        .collect();
    entries.push(sampler_entry(5, wgpu::SamplerBindingType::Filtering));
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("stage-material-layout"),
        entries: &entries,
    })
}

/// 光照资源布局：方向光/聚光阴影贴图、点光深度数组与比较采样器，
/// 随后是环境背景、辐照度、镜面预滤波与采样器。绑定号与两个着色器的
/// `@group(3)` 声明一一对应，改动时两边一起改。
pub(super) fn lighting_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entries = vec![
        texture_entry(
            SHADOW_BINDINGS[0],
            wgpu::TextureViewDimension::D2Array,
            wgpu::TextureSampleType::Depth,
        ),
        texture_entry(
            SHADOW_BINDINGS[1],
            wgpu::TextureViewDimension::D2Array,
            wgpu::TextureSampleType::Depth,
        ),
        sampler_entry(SHADOW_BINDINGS[2], wgpu::SamplerBindingType::Comparison),
        texture_entry(
            ENV_BINDINGS[0],
            wgpu::TextureViewDimension::D2,
            wgpu::TextureSampleType::Float { filterable: true },
        ),
        texture_entry(
            ENV_BINDINGS[1],
            wgpu::TextureViewDimension::D2,
            wgpu::TextureSampleType::Float { filterable: true },
        ),
        texture_entry(
            ENV_BINDINGS[2],
            wgpu::TextureViewDimension::D2,
            wgpu::TextureSampleType::Float { filterable: true },
        ),
        sampler_entry(ENV_BINDINGS[3], wgpu::SamplerBindingType::Filtering),
    ];
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("stage-lighting-layout"),
        entries: &entries,
    })
}

pub(super) fn material_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    views: [&wgpu::TextureView; 5],
) -> wgpu::BindGroup {
    let mut entries: Vec<wgpu::BindGroupEntry<'_>> = views
        .iter()
        .enumerate()
        .map(|(index, view)| wgpu::BindGroupEntry {
            binding: index as u32,
            resource: wgpu::BindingResource::TextureView(view),
        })
        .collect();
    entries.push(wgpu::BindGroupEntry {
        binding: 5,
        resource: wgpu::BindingResource::Sampler(sampler),
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("stage-material-group"),
        layout,
        entries: &entries,
    })
}

/// 阴影贴图加一套环境贴图的光照资源绑定组。
pub(super) fn lighting_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shadow_sampler: &wgpu::Sampler,
    env_sampler: &wgpu::Sampler,
    shadows: &ShadowTextures,
    environment: &GpuEnvironment,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("stage-lighting-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: SHADOW_BINDINGS[0],
                resource: wgpu::BindingResource::TextureView(&shadows.maps_view),
            },
            wgpu::BindGroupEntry {
                binding: SHADOW_BINDINGS[1],
                resource: wgpu::BindingResource::TextureView(&shadows.point_view),
            },
            wgpu::BindGroupEntry {
                binding: SHADOW_BINDINGS[2],
                resource: wgpu::BindingResource::Sampler(shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: ENV_BINDINGS[0],
                resource: wgpu::BindingResource::TextureView(&environment.background_view),
            },
            wgpu::BindGroupEntry {
                binding: ENV_BINDINGS[1],
                resource: wgpu::BindingResource::TextureView(&environment.irradiance_view),
            },
            wgpu::BindGroupEntry {
                binding: ENV_BINDINGS[2],
                resource: wgpu::BindingResource::TextureView(&environment.specular_view),
            },
            wgpu::BindGroupEntry {
                binding: ENV_BINDINGS[3],
                resource: wgpu::BindingResource::Sampler(env_sampler),
            },
        ],
    })
}
