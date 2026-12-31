//! 数字人舞台渲染器：GPU 蒙皮、聚光灯阴影、补光、地面与背景、离屏捕获。
//!
//! 与旧场景渲染路径不同，这里不做整帧 CPU 读回：交互窗口直接绘制到交换链纹理并 present，
//! 只有捕获证据时才把解析后的单帧读回成 PNG。
//!
//! 绑定组只有两组：
//! - group 0：帧 uniform、蒙皮调色板（128 矩阵）、聚光灯阴影贴图与比较采样器；
//! - group 1：材质基础色贴图、采样器与材质参数 uniform。

use std::{collections::HashMap, num::NonZeroU64, sync::mpsc, time::Instant};

use anyhow::{Context, Result, anyhow, ensure};
use glam::{Mat4, Vec3};

use crate::{
    character::{
        CharacterAnchors, CharacterAsset, CharacterTexture, MAX_JOINTS, SKINNED_VERTEX_BYTES,
    },
    render::{
        BackendInfo, DEPTH_FORMAT, Frame, GpuContext, padded_bytes_per_row, strip_row_padding,
        validate_size,
    },
    show::{DirectedCamera, LightRig},
};

/// 聚光灯阴影贴图边长。
pub const SHADOW_MAP_SIZE: u32 = 1024;
/// 主通道多重采样数。
pub const SHOW_MSAA_SAMPLES: u32 = 4;
/// 帧 uniform 字节数：3 个 mat4 + 10 个 vec4。
pub const FRAME_UNIFORM_SIZE: u64 = 352;
/// 蒙皮调色板 uniform 字节数：128 个 mat4。
pub const PALETTE_UNIFORM_SIZE: u64 = (MAX_JOINTS * 64) as u64;
/// 材质 uniform 字节数：基础色因子与 PBR 参数。
pub const MATERIAL_UNIFORM_SIZE: u64 = 32;
/// 舞台渲染器着色器源码。
pub const SHOW_SHADER: &str = include_str!("show.wgsl");

const SKINNED_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 5] = [
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 0,
        shader_location: 0,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x3,
        offset: 12,
        shader_location: 1,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: 24,
        shader_location: 2,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 32,
        shader_location: 3,
    },
    wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x4,
        offset: 48,
        shader_location: 4,
    },
];

const GROUND_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    format: wgpu::VertexFormat::Float32x3,
    offset: 0,
    shader_location: 0,
}];

/// 一次舞台绘制的输入。
pub struct ShowFrameParams<'a> {
    pub camera: &'a DirectedCamera,
    pub lighting: &'a LightRig,
    pub character: &'a GpuCharacter,
    /// 世界空间蒙皮调色板（每关节 4x4）。
    pub palette: &'a [Mat4],
    pub anchors: &'a CharacterAnchors,
}

/// 单帧渲染统计。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShowRenderStats {
    pub width: u32,
    pub height: u32,
    /// 主通道绘制调用数（背景 + 地面 + 角色图元）。
    pub draw_calls: usize,
    /// 主通道与阴影通道三角形总数。
    pub triangles: usize,
    /// 阴影通道绘制调用数。
    pub shadow_draws: usize,
    /// CPU 侧编码与提交耗时（毫秒）。
    pub encode_submit_ms: f64,
    /// 提交后等待 GPU 完成或读回映射耗时（毫秒）。
    pub gpu_wait_ms: f64,
    /// 单帧总耗时（毫秒）。
    pub total_ms: f64,
}

impl ShowRenderStats {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "width": self.width,
            "height": self.height,
            "draw_calls": self.draw_calls,
            "triangles": self.triangles,
            "shadow_draws": self.shadow_draws,
            "encode_submit_ms": self.encode_submit_ms,
            "gpu_wait_ms": self.gpu_wait_ms,
            "total_ms": self.total_ms,
        })
    }
}

/// 上传到 GPU 的角色统计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuCharacterStats {
    pub primitives: usize,
    pub materials: usize,
    pub textures: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub vertex_bytes: usize,
    pub joints: usize,
}

impl GpuCharacterStats {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "primitives": self.primitives,
            "materials": self.materials,
            "textures": self.textures,
            "vertices": self.vertices,
            "triangles": self.triangles,
            "vertex_bytes": self.vertex_bytes,
            "joints": self.joints,
        })
    }
}

struct GpuSkinnedPrimitive {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    triangles: usize,
    material: Option<usize>,
}

struct GpuMaterial {
    bind_group: wgpu::BindGroup,
    _buffer: wgpu::Buffer,
}

/// 上传后的角色 GPU 资源。
pub struct GpuCharacter {
    primitives: Vec<GpuSkinnedPrimitive>,
    materials: Vec<GpuMaterial>,
    _textures: Vec<wgpu::Texture>,
    pub stats: GpuCharacterStats,
}

struct FormatPipelines {
    character: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    background: wgpu::RenderPipeline,
}

struct MsaaTargets {
    key: (u32, u32, wgpu::TextureFormat),
    _color: wgpu::Texture,
    color_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

struct CaptureTarget {
    width: u32,
    height: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    padded: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct DrawStats {
    draw_calls: usize,
    triangles: usize,
    shadow_draws: usize,
}

/// 数字人舞台渲染器。
pub struct ShowRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub backend: BackendInfo,
    max_texture_dimension_2d: u32,
    _group0_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    frame_buffer: wgpu::Buffer,
    palette_buffer: wgpu::Buffer,
    palette_scratch: Vec<u8>,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    group0: wgpu::BindGroup,
    _shadow_group_layout: wgpu::BindGroupLayout,
    shadow_group: wgpu::BindGroup,
    material_sampler: wgpu::Sampler,
    default_white_texture: wgpu::Texture,
    _default_white_view: wgpu::TextureView,
    default_material: GpuMaterial,
    ground_buffer: wgpu::Buffer,
    shadow_pipeline: wgpu::RenderPipeline,
    formats: HashMap<wgpu::TextureFormat, FormatPipelines>,
    msaa: Option<MsaaTargets>,
    capture: Option<CaptureTarget>,
}

impl ShowRenderer {
    pub fn new(context: &GpuContext) -> Result<Self> {
        let device = context.device.clone();
        let queue = context.queue.clone();
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let built = Self::build(context, device, queue);
        let scope_error = pollster::block_on(scope.pop());
        match (built, scope_error) {
            (Err(error), _) => Err(error),
            (Ok(_), Some(error)) => Err(anyhow!("舞台渲染管线创建失败：{error}")),
            (Ok(renderer), None) => Ok(renderer),
        }
    }

    fn build(context: &GpuContext, device: wgpu::Device, queue: wgpu::Queue) -> Result<Self> {
        let group0_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("show-group0-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(FRAME_UNIFORM_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(PALETTE_UNIFORM_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("show-material-layout"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(MATERIAL_UNIFORM_SIZE),
                    },
                    count: None,
                },
            ],
        });
        // 阴影通道只写深度、只读帧 uniform；不能把同一张阴影贴图绑进正在写入它的通道。
        let shadow_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("show-shadow-group-layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(FRAME_UNIFORM_SIZE),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(PALETTE_UNIFORM_SIZE),
                        },
                        count: None,
                    },
                ],
            });
        let single_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("show-single-layout"),
            bind_group_layouts: &[Some(&group0_layout)],
            immediate_size: 0,
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("show-shadow-pipeline-layout"),
                bind_group_layouts: &[Some(&shadow_group_layout)],
                immediate_size: 0,
            });
        let material_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("show-material-pipeline-layout"),
                bind_group_layouts: &[Some(&group0_layout), Some(&material_layout)],
                immediate_size: 0,
            });

        let frame_buffer = create_buffer(
            &device,
            &queue,
            "show-frame-uniform",
            &vec![0u8; FRAME_UNIFORM_SIZE as usize],
            wgpu::BufferUsages::UNIFORM,
        );
        let palette_buffer = create_buffer(
            &device,
            &queue,
            "show-skin-palette",
            &vec![0u8; PALETTE_UNIFORM_SIZE as usize],
            wgpu::BufferUsages::UNIFORM,
        );

        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("show-shadow-map"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("show-shadow-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("show-group0"),
            layout: &group0_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: palette_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("show-shadow-group"),
            layout: &shadow_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: palette_buffer.as_entire_binding(),
                },
            ],
        });

        let material_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("show-material-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let default_white_texture = create_solid_texture(&device, &queue, "show-white", [255; 4])?;
        let default_white_view =
            default_white_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let default_material = create_material(
            &device,
            &queue,
            &material_layout,
            &material_sampler,
            &default_white_view,
            [1.0, 1.0, 1.0, 1.0],
            0.72,
            0.0,
        );

        let mut ground_bytes = Vec::with_capacity(6 * 12);
        for vertex in [
            [-40.0f32, 0.0, -40.0],
            [40.0, 0.0, -40.0],
            [40.0, 0.0, 40.0],
            [-40.0, 0.0, -40.0],
            [40.0, 0.0, 40.0],
            [-40.0, 0.0, 40.0],
        ] {
            for value in vertex {
                ground_bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        let ground_buffer = create_buffer(
            &device,
            &queue,
            "show-ground-plane",
            &ground_bytes,
            wgpu::BufferUsages::VERTEX,
        );

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("show-shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHOW_SHADER)),
        });
        let compilation = pollster::block_on(shader.get_compilation_info());
        let errors: Vec<String> = compilation
            .messages
            .iter()
            .filter(|message| message.message_type == wgpu::CompilationMessageType::Error)
            .map(|message| match &message.location {
                Some(location) => format!(
                    "第 {} 行第 {} 列：{}",
                    location.line_number, location.line_position, message.message
                ),
                None => message.message.clone(),
            })
            .collect();
        if !errors.is_empty() {
            return Err(anyhow!("舞台着色器编译失败：\n{}", errors.join("\n")));
        }
        let shadow_pipeline = create_shadow_pipeline(&device, &shader, &shadow_pipeline_layout);
        let mut formats = HashMap::new();
        for format in [
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Bgra8Unorm,
        ] {
            formats.insert(
                format,
                create_format_pipelines(
                    &device,
                    &shader,
                    &single_layout,
                    &material_pipeline_layout,
                    format,
                ),
            );
        }

        Ok(Self {
            device,
            queue,
            backend: context.info.clone(),
            max_texture_dimension_2d: context.max_texture_dimension_2d,
            _group0_layout: group0_layout,
            material_layout,
            frame_buffer,
            palette_buffer,
            palette_scratch: vec![0u8; PALETTE_UNIFORM_SIZE as usize],
            _shadow_texture: shadow_texture,
            shadow_view,
            group0,
            _shadow_group_layout: shadow_group_layout,
            shadow_group,
            material_sampler,
            default_white_texture,
            _default_white_view: default_white_view,
            default_material,
            ground_buffer,
            shadow_pipeline,
            formats,
            msaa: None,
            capture: None,
        })
    }

    /// 上传角色网格、贴图与材质绑定组。
    pub fn upload_character(&self, asset: &CharacterAsset) -> Result<GpuCharacter> {
        let mut primitives = Vec::new();
        let mut stats = GpuCharacterStats {
            primitives: 0,
            materials: 0,
            textures: 0,
            vertices: 0,
            triangles: 0,
            vertex_bytes: 0,
            joints: asset.joint_nodes.len(),
        };
        for primitive in &asset.primitives {
            ensure!(!primitive.vertices.is_empty(), "蒙皮图元没有顶点");
            ensure!(!primitive.indices.is_empty(), "蒙皮图元没有索引");
            let mut vertex_bytes =
                Vec::with_capacity(primitive.vertices.len() * SKINNED_VERTEX_BYTES);
            for vertex in &primitive.vertices {
                vertex.write_bytes(&mut vertex_bytes);
            }
            let mut index_bytes = Vec::with_capacity(primitive.indices.len() * 4);
            for index in &primitive.indices {
                index_bytes.extend_from_slice(&index.to_le_bytes());
            }
            let vertex_buffer = create_buffer(
                &self.device,
                &self.queue,
                "show-skinned-vertex",
                &vertex_bytes,
                wgpu::BufferUsages::VERTEX,
            );
            let index_buffer = create_buffer(
                &self.device,
                &self.queue,
                "show-skinned-index",
                &index_bytes,
                wgpu::BufferUsages::INDEX,
            );
            let triangles = primitive.indices.len() / 3;
            stats.primitives += 1;
            stats.vertices += primitive.vertices.len();
            stats.vertex_bytes += vertex_bytes.len();
            stats.triangles += triangles;
            primitives.push(GpuSkinnedPrimitive {
                vertex_buffer,
                index_buffer,
                index_count: u32::try_from(primitive.indices.len()).context("索引数超出 u32")?,
                triangles,
                material: primitive.material,
            });
        }
        let mut materials = Vec::new();
        let mut textures_keep = Vec::new();
        for material in &asset.materials {
            let texture = match material.base_color_texture {
                Some(index) => {
                    let source = asset
                        .textures
                        .get(index)
                        .ok_or_else(|| anyhow!("材质引用的贴图下标 {index} 不存在"))?;
                    let texture = create_character_texture(&self.device, &self.queue, source)?;
                    Some(texture)
                }
                None => None,
            };
            let view = match &texture {
                Some(texture) => texture.create_view(&wgpu::TextureViewDescriptor::default()),
                None => self
                    .default_white_texture
                    .create_view(&wgpu::TextureViewDescriptor::default()),
            };
            let factor = material.base_color_factor;
            let gpu_material = create_material(
                &self.device,
                &self.queue,
                &self.material_layout,
                &self.material_sampler,
                &view,
                factor,
                material.roughness_factor,
                material.metallic_factor,
            );
            if let Some(texture) = texture {
                textures_keep.push(texture);
                stats.textures += 1;
            }
            materials.push(gpu_material);
            stats.materials += 1;
        }
        Ok(GpuCharacter {
            primitives,
            materials,
            _textures: textures_keep,
            stats,
        })
    }

    /// 把一帧直接绘制到交换链纹理、present，然后等待 GPU 完成并返回耗时统计。
    pub fn render_surface(
        &mut self,
        texture: wgpu::SurfaceTexture,
        params: &ShowFrameParams<'_>,
    ) -> Result<ShowRenderStats> {
        let start = Instant::now();
        let format = texture.texture.format();
        let size = texture.texture.size();
        let (width, height) = (size.width, size.height);
        ensure!(width > 0 && height > 0, "交换链纹理尺寸为 0");
        ensure!(
            self.formats.contains_key(&format),
            "不支持的交换链格式 {format:?}（需要 Rgba8Unorm 或 Bgra8Unorm）"
        );
        validate_size(width, height, self.max_texture_dimension_2d)?;
        self.ensure_msaa(width, height, format)?;
        self.write_uniforms(params, width, height);
        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("show-surface-frame"),
            });
        let draws = self.encode_passes(&mut encoder, &view, format, params)?;
        self.queue.submit([encoder.finish()]);
        let encode_submit_ms = start.elapsed().as_secs_f64() * 1000.0;
        self.queue.present(texture);
        let wait_start = Instant::now();
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("等待舞台呈现帧完成失败")?;
        let gpu_wait_ms = wait_start.elapsed().as_secs_f64() * 1000.0;
        let total_ms = start.elapsed().as_secs_f64() * 1000.0;
        Ok(ShowRenderStats {
            width,
            height,
            draw_calls: draws.draw_calls,
            triangles: draws.triangles,
            shadow_draws: draws.shadow_draws,
            encode_submit_ms,
            gpu_wait_ms,
            total_ms,
        })
    }

    /// 离屏渲染一帧并读回紧密 RGBA8 像素（用于截图与动态帧序列证据）。
    pub fn capture(
        &mut self,
        width: u32,
        height: u32,
        params: &ShowFrameParams<'_>,
    ) -> Result<(Frame, ShowRenderStats)> {
        validate_size(width, height, self.max_texture_dimension_2d)?;
        let start = Instant::now();
        self.ensure_capture(width, height)?;
        self.ensure_msaa(width, height, wgpu::TextureFormat::Rgba8Unorm)?;
        self.write_uniforms(params, width, height);
        let capture = self.capture.as_ref().context("舞台捕获目标尚未创建")?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("show-capture-frame"),
            });
        let draws = self.encode_passes(
            &mut encoder,
            &capture.view,
            wgpu::TextureFormat::Rgba8Unorm,
            params,
        )?;
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &capture.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &capture.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(capture.padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let wait_start = Instant::now();
        let encode_submit_ms = wait_start.duration_since(start).as_secs_f64() * 1000.0;

        let slice = capture.readback.slice(..);
        let (sender, receiver) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .context("等待舞台捕获读回失败")?;
        receiver
            .recv()
            .context("没有收到舞台捕获读回回调")?
            .context("舞台捕获缓冲映射失败")?;
        let padded = {
            let mapped = slice
                .get_mapped_range()
                .context("无法访问舞台捕获缓冲映射")?;
            mapped.to_vec()
        };
        capture.readback.unmap();
        let gpu_wait_ms = wait_start.elapsed().as_secs_f64() * 1000.0;
        let rgba = strip_row_padding(&padded, width, height, capture.padded)?;
        let total_ms = start.elapsed().as_secs_f64() * 1000.0;
        let frame = Frame {
            width,
            height,
            rgba,
            padded_bytes_per_row: capture.padded,
        };
        let stats = ShowRenderStats {
            width,
            height,
            draw_calls: draws.draw_calls,
            triangles: draws.triangles,
            shadow_draws: draws.shadow_draws,
            encode_submit_ms,
            gpu_wait_ms,
            total_ms,
        };
        Ok((frame, stats))
    }

    fn ensure_msaa(&mut self, width: u32, height: u32, format: wgpu::TextureFormat) -> Result<()> {
        let key = (width, height, format);
        if self.msaa.as_ref().is_some_and(|target| target.key == key) {
            return Ok(());
        }
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("show-msaa-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: SHOW_MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("show-msaa-depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: SHOW_MSAA_SAMPLES,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        self.msaa = Some(MsaaTargets {
            key,
            _color: color,
            color_view,
            _depth: depth,
            depth_view,
        });
        Ok(())
    }

    fn ensure_capture(&mut self, width: u32, height: u32) -> Result<()> {
        if self
            .capture
            .as_ref()
            .is_some_and(|target| target.width == width && target.height == height)
        {
            return Ok(());
        }
        let padded = padded_bytes_per_row(width)?;
        let required = u64::from(padded)
            .checked_mul(u64::from(height))
            .context("舞台捕获缓冲长度溢出")?;
        ensure!(
            required <= self.device.limits().max_buffer_size,
            "舞台捕获缓冲需要 {required} 字节，超出设备上限"
        );
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("show-capture-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("show-capture-readback"),
            size: required,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.capture = Some(CaptureTarget {
            width,
            height,
            texture,
            view,
            readback,
            padded,
        });
        Ok(())
    }

    fn write_uniforms(&mut self, params: &ShowFrameParams<'_>, width: u32, height: u32) {
        let lighting = params.lighting;
        let mut bytes = Vec::with_capacity(FRAME_UNIFORM_SIZE as usize);
        push_mat4(&mut bytes, params.camera.view_projection());
        push_mat4(&mut bytes, lighting.key_view_proj);
        push_mat4(&mut bytes, lighting.key_shadow_matrix);
        let camera = params.camera.position;
        push_vec4(&mut bytes, [camera.x, camera.y, camera.z, 0.0]);
        push_vec4(
            &mut bytes,
            [
                lighting.key_position.x,
                lighting.key_position.y,
                lighting.key_position.z,
                lighting.key_range,
            ],
        );
        let key_color = if lighting.key_enabled {
            lighting.key_color_intensity
        } else {
            Vec3::ZERO
        };
        push_vec4(&mut bytes, [key_color.x, key_color.y, key_color.z, 0.0]);
        let axis = (lighting.key_target - lighting.key_position).normalize_or_zero();
        push_vec4(&mut bytes, [axis.x, axis.y, axis.z, lighting.key_inner_cos]);
        push_vec4(
            &mut bytes,
            [
                lighting.key_outer_cos,
                if lighting.key_enabled { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        );
        push_vec4(
            &mut bytes,
            [
                lighting.fill_position.x,
                lighting.fill_position.y,
                lighting.fill_position.z,
                lighting.fill_range,
            ],
        );
        let fill_color = if lighting.fill_enabled {
            lighting.fill_color_intensity
        } else {
            Vec3::ZERO
        };
        push_vec4(&mut bytes, [fill_color.x, fill_color.y, fill_color.z, 0.0]);
        push_vec4(
            &mut bytes,
            [
                lighting.ambient_intensity,
                lighting.background_intensity,
                lighting.floor_intensity,
                0.0,
            ],
        );
        let root = params.anchors.root;
        push_vec4(&mut bytes, [root.x, root.y, root.z, params.anchors.height]);
        push_vec4(
            &mut bytes,
            [
                width as f32,
                height as f32,
                1.0 / width.max(1) as f32,
                1.0 / height.max(1) as f32,
            ],
        );
        debug_assert_eq!(bytes.len() as u64, FRAME_UNIFORM_SIZE);
        self.queue.write_buffer(&self.frame_buffer, 0, &bytes);

        let count = params.palette.len().min(MAX_JOINTS);
        for (index, matrix) in params.palette.iter().take(count).enumerate() {
            let columns = matrix.to_cols_array();
            let base = index * 64;
            for (column, value) in columns.iter().enumerate() {
                let offset = base + column * 4;
                self.palette_scratch[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        if count > 0 {
            self.queue
                .write_buffer(&self.palette_buffer, 0, &self.palette_scratch[..count * 64]);
        }
    }

    fn encode_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        params: &ShowFrameParams<'_>,
    ) -> Result<DrawStats> {
        let pipelines = self
            .formats
            .get(&target_format)
            .ok_or_else(|| anyhow!("不支持的舞台渲染目标格式：{target_format:?}"))?;
        let msaa = self.msaa.as_ref().context("缺少 MSAA 渲染目标")?;
        let mut stats = DrawStats::default();
        if params.lighting.key_enabled {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("show-shadow-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_group, &[]);
            for primitive in &params.character.primitives {
                pass.set_vertex_buffer(0, primitive.vertex_buffer.slice(..));
                pass.set_index_buffer(primitive.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..primitive.index_count, 0, 0..1);
                stats.shadow_draws += 1;
                stats.triangles += primitive.triangles;
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("show-main-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &msaa.color_view,
                    depth_slice: None,
                    resolve_target: Some(target_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &msaa.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.group0, &[]);
            pass.set_pipeline(&pipelines.background);
            pass.draw(0..3, 0..1);
            stats.draw_calls += 1;
            pass.set_pipeline(&pipelines.ground);
            pass.set_vertex_buffer(0, self.ground_buffer.slice(..));
            pass.draw(0..6, 0..1);
            stats.draw_calls += 1;
            stats.triangles += 2;
            pass.set_pipeline(&pipelines.character);
            for primitive in &params.character.primitives {
                let bind_group = primitive
                    .material
                    .and_then(|index| params.character.materials.get(index))
                    .map(|material| &material.bind_group)
                    .unwrap_or(&self.default_material.bind_group);
                pass.set_bind_group(1, bind_group, &[]);
                pass.set_vertex_buffer(0, primitive.vertex_buffer.slice(..));
                pass.set_index_buffer(primitive.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..primitive.index_count, 0, 0..1);
                stats.draw_calls += 1;
                stats.triangles += primitive.triangles;
            }
        }
        Ok(stats)
    }
}

fn create_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytes);
    buffer
}

fn create_solid_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    rgba: [u8; 4],
) -> Result<wgpu::Texture> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    Ok(texture)
}

fn create_character_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &CharacterTexture,
) -> Result<wgpu::Texture> {
    ensure!(
        source.width > 0 && source.height > 0,
        "角色贴图尺寸必须大于 0"
    );
    let expected = source.width as usize * source.height as usize * 4;
    ensure!(
        source.rgba.len() == expected,
        "角色贴图像素长度 {} 与 {}x{} 不一致",
        source.rgba.len(),
        source.width,
        source.height
    );
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("show-base-color"),
        size: wgpu::Extent3d {
            width: source.width,
            height: source.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &source.rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(source.width * 4),
            rows_per_image: Some(source.height),
        },
        wgpu::Extent3d {
            width: source.width,
            height: source.height,
            depth_or_array_layers: 1,
        },
    );
    Ok(texture)
}

fn material_bytes(base_color: [f32; 4], roughness: f32, metallic: f32) -> [u8; 32] {
    let mut bytes = [0u8; 32];
    for (index, value) in base_color.iter().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (index, value) in [roughness, metallic, 0.0, 0.0].iter().enumerate() {
        let offset = 16 + index * 4;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn create_material(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    base_color: [f32; 4],
    roughness: f32,
    metallic: f32,
) -> GpuMaterial {
    let bytes = material_bytes(base_color, roughness, metallic);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("show-material-uniform"),
        size: MATERIAL_UNIFORM_SIZE,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, &bytes);
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("show-material"),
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
            wgpu::BindGroupEntry {
                binding: 2,
                resource: buffer.as_entire_binding(),
            },
        ],
    });
    GpuMaterial {
        bind_group,
        _buffer: buffer,
    }
}

fn push_mat4(bytes: &mut Vec<u8>, matrix: Mat4) {
    for value in matrix.to_cols_array() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

fn push_vec4(bytes: &mut Vec<u8>, values: [f32; 4]) {
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

fn create_shadow_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("show-shadow-pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_shadow"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: SKINNED_VERTEX_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &SKINNED_VERTEX_ATTRIBUTES,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            front_face: wgpu::FrontFace::Ccw,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    })
}

fn create_format_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    single_layout: &wgpu::PipelineLayout,
    material_layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
) -> FormatPipelines {
    let color_target = || {
        Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let character = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("show-character-pipeline"),
        layout: Some(material_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_character"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: SKINNED_VERTEX_BYTES as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &SKINNED_VERTEX_ATTRIBUTES,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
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
        multisample: wgpu::MultisampleState {
            count: SHOW_MSAA_SAMPLES,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_character"),
            targets: &[color_target()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    let ground = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("show-ground-pipeline"),
        layout: Some(single_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_ground"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &GROUND_VERTEX_ATTRIBUTES,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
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
        multisample: wgpu::MultisampleState {
            count: SHOW_MSAA_SAMPLES,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_ground"),
            targets: &[color_target()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    let background = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("show-background-pipeline"),
        layout: Some(single_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_background"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            front_face: wgpu::FrontFace::Ccw,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SHOW_MSAA_SAMPLES,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_background"),
            targets: &[color_target()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    FormatPipelines {
        character,
        ground,
        background,
    }
}
