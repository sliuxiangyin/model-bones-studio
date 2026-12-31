//! 场景绘制管线：无光照基础色着色、深度测试与三组绑定。
//!
//! 绑定组 0 是帧 uniform（视图投影），绑定组 1 是按绘制偏移的 uniform
//! （模型矩阵、基础色因子与贴图开关），绑定组 2 是基础色纹理与采样器。

use std::borrow::Cow;
use std::num::NonZeroU64;

use anyhow::Result;

use crate::asset::ImageData;

use super::device::GpuContext;
use super::gpu_asset::{GpuTexture, VERTEX_STRIDE, create_texture};
use super::lit::LitPipelines;
use super::offscreen::TARGET_FORMAT;

/// 着色器源码。
pub const SHADER_SOURCE: &str = include_str!("scene.wgsl");

/// 帧 uniform 字节数：一个 4×4 矩阵。
pub const FRAME_UNIFORM_SIZE: u64 = 64;

/// 每个绘制 uniform 的字节数：模型矩阵 64、基础色 16、标志 16。
pub const DRAW_UNIFORM_SIZE: u64 = 96;

/// 深度目标格式。
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// 场景绘制管线及其绑定布局。
///
/// 同时持有光照路径的管线集合：宿主只建一套管线，无灯光配置的场景继续用
/// 无光照管线，带灯光配置的场景用 `lit()`。
pub struct ScenePipeline {
    pipeline: wgpu::RenderPipeline,
    frame_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white_group: wgpu::BindGroup,
    _white: GpuTexture,
    draw_stride: u64,
    lit: LitPipelines,
}

impl ScenePipeline {
    /// 建管线、采样器与 1×1 白色兜底纹理。设备只在这里用一次，不按资产另建。
    pub fn new(context: &GpuContext) -> Result<Self> {
        let device = &context.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stage-scene-shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER_SOURCE)),
        });
        let frame_layout = uniform_layout(
            device,
            "stage-frame-layout",
            false,
            wgpu::ShaderStages::VERTEX,
            FRAME_UNIFORM_SIZE,
        );
        let draw_layout = uniform_layout(
            device,
            "stage-draw-layout",
            true,
            wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            DRAW_UNIFORM_SIZE,
        );
        let texture_layout = texture_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("stage-scene-layout"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&draw_layout),
                Some(&texture_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = scene_pipeline(device, &module, &layout);
        let sampler = base_color_sampler(device);
        let white = create_texture(
            context,
            "stage-white",
            &ImageData {
                name: None,
                width: 1,
                height: 1,
                rgba: vec![255, 255, 255, 255],
            },
        )?;
        let white_group = texture_bind_group(device, &texture_layout, &sampler, &white.view);
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(1));
        let draw_stride = DRAW_UNIFORM_SIZE.div_ceil(alignment) * alignment;
        let lit = LitPipelines::new(context)?;
        Ok(Self {
            pipeline,
            frame_layout,
            draw_layout,
            texture_layout,
            sampler,
            white_group,
            _white: white,
            draw_stride,
            lit,
        })
    }

    pub fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }

    /// 光照路径的管线集合。
    pub fn lit(&self) -> &LitPipelines {
        &self.lit
    }

    /// 相邻绘制 uniform 的字节间隔，已按设备要求对齐。
    pub fn draw_stride(&self) -> u64 {
        self.draw_stride
    }

    /// 没有基础色贴图的材质使用的白色兜底绑定组。
    pub fn white_bind_group(&self) -> &wgpu::BindGroup {
        &self.white_group
    }

    pub fn texture_bind_group(
        &self,
        context: &GpuContext,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        texture_bind_group(&context.device, &self.texture_layout, &self.sampler, view)
    }

    pub fn frame_bind_group(&self, context: &GpuContext, buffer: &wgpu::Buffer) -> wgpu::BindGroup {
        uniform_bind_group(
            &context.device,
            &self.frame_layout,
            buffer,
            FRAME_UNIFORM_SIZE,
        )
    }

    pub fn draw_bind_group(&self, context: &GpuContext, buffer: &wgpu::Buffer) -> wgpu::BindGroup {
        uniform_bind_group(
            &context.device,
            &self.draw_layout,
            buffer,
            DRAW_UNIFORM_SIZE,
        )
    }
}

/// 顶点布局：位置 3×f32 在前、UV 2×f32 在后；与光照路径共用 48 字节顶点，
/// 无光照着色器只读位置与 UV，中间 28 字节的法线与切线不参与。
const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 2] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 40,
        shader_location: 1,
    },
];

/// 基础色纹理与采样器的绑定布局。
fn texture_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("stage-texture-layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// 场景绘制管线：无光照基础色、关闭剔除、深度 LessEqual 且写入。
fn scene_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("stage-scene-pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: VERTEX_STRIDE as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &VERTEX_ATTRIBUTES,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            // P1 关闭剔除：镜像与背面朝外的资产都能看见，绕序处理留到灯光阶段。
            cull_mode: None,
            front_face: wgpu::FrontFace::Ccw,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: TARGET_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// 基础色采样器：线性过滤、不重复寻址。
fn base_color_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("stage-base-color-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..wgpu::SamplerDescriptor::default()
    })
}

fn uniform_layout(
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

fn uniform_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
    size: u64,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("stage-uniform-group"),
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

fn texture_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("stage-texture-group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}
