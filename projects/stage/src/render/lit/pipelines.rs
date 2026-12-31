//! 光照路径的管线集合、布局与默认资源。
//!
//! 场景管线按「多重采样 × 混合 × 背面剔除 × 绕序」组合共 16 条，阴影一条，
//! 背景按多重采样分两条。所有场景管线共用同一套绑定组布局，绘制时只换管线。
//! 整帧只用四个绑定组（帧、绘制、材质、阴影与环境合并的光照资源），不超过设备上限。
//! 着色器或布局校验失败时由错误作用域转成可读错误，不让进程在管线创建处崩溃。

use anyhow::{Result, anyhow};

use crate::asset::ImageData;

use super::super::{
    device::GpuContext,
    gpu_asset::{GpuTexture, create_texture},
};
use super::{
    descriptors::{background_pipeline, scene_pipeline, shader_module, shadow_pipeline},
    env::{GpuEnvironment, create_empty_environment},
    layouts::{
        lighting_bind_group, lighting_layout, material_bind_group, material_layout,
        uniform_bind_group, uniform_layout,
    },
    shadow::ShadowTextures,
    uniforms::{DRAW_UNIFORM_SIZE, FRAME_UNIFORM_SIZE, SHADOW_FRAME_SIZE},
};

/// 光照路径支持的两种多重采样数。
pub const SAMPLE_COUNTS: [u32; 2] = [1, 4];

/// 场景着色器源码。
pub const LIT_SHADER: &str = include_str!("shaders/lit.wgsl");
/// 阴影深度着色器源码。
pub const SHADOW_SHADER: &str = include_str!("shaders/shadow.wgsl");
/// 背景着色器源码。
pub const BACKGROUND_SHADER: &str = include_str!("shaders/background.wgsl");

/// 材质贴图槽位：基础色、金属粗糙度、法线、遮蔽、自发光。
pub const MATERIAL_SLOTS: usize = 5;

/// 光照路径的全部管线、布局与默认资源。
pub struct LitPipelines {
    pub frame_layout: wgpu::BindGroupLayout,
    pub draw_layout: wgpu::BindGroupLayout,
    pub shadow_frame_layout: wgpu::BindGroupLayout,
    pub material_layout: wgpu::BindGroupLayout,
    /// 阴影与环境合并的光照资源布局。
    pub lighting_layout: wgpu::BindGroupLayout,
    /// 相邻绘制 uniform 的字节间隔，已按设备要求对齐。
    pub draw_stride: u64,
    /// 相邻阴影通道帧 uniform 的字节间隔。
    pub shadow_frame_stride: u64,
    pub material_sampler: wgpu::Sampler,
    pub shadow_sampler: wgpu::Sampler,
    pub env_sampler: wgpu::Sampler,
    pub default_material: wgpu::BindGroup,
    /// 阴影贴图加黑色占位环境的默认光照资源组。
    pub default_lighting: wgpu::BindGroup,
    pub shadow_textures: ShadowTextures,
    /// 材质缺贴图时按槽位使用的默认视图：白、白、平坦法线、白、白。
    pub default_views: [wgpu::TextureView; MATERIAL_SLOTS],
    _defaults: [GpuTexture; MATERIAL_SLOTS],
    scene_pipelines: Vec<wgpu::RenderPipeline>,
    background_pipelines: Vec<wgpu::RenderPipeline>,
    pub shadow_pipeline: wgpu::RenderPipeline,
}

impl LitPipelines {
    /// 建全部管线与默认资源；着色器与布局的校验错误转成返回值。
    pub fn new(context: &GpuContext) -> Result<Self> {
        let device = &context.device;
        let scope_guard = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let built = Self::build(context);
        let scope = pollster::block_on(scope_guard.pop());
        match (built, scope) {
            (Err(error), _) => Err(error),
            (Ok(_), Some(error)) => Err(anyhow!("光照管线创建失败：{error}")),
            (Ok(pipelines), None) => Ok(pipelines),
        }
    }

    fn build(context: &GpuContext) -> Result<Self> {
        let device = &context.device;
        let lit_module = shader_module(device, "stage-lit-shader", LIT_SHADER);
        let shadow_module = shader_module(device, "stage-shadow-shader", SHADOW_SHADER);
        let background_module = shader_module(device, "stage-background-shader", BACKGROUND_SHADER);

        let frame_layout = uniform_layout(
            device,
            "stage-lit-frame-layout",
            false,
            wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            FRAME_UNIFORM_SIZE,
        );
        let draw_layout = uniform_layout(
            device,
            "stage-lit-draw-layout",
            true,
            wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            DRAW_UNIFORM_SIZE,
        );
        let shadow_frame_layout = uniform_layout(
            device,
            "stage-shadow-frame-layout",
            true,
            wgpu::ShaderStages::VERTEX,
            SHADOW_FRAME_SIZE,
        );
        let material_layout = material_layout(device);
        let lighting_layout = lighting_layout(device);

        let scene_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("stage-lit-layout"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&draw_layout),
                Some(&material_layout),
                Some(&lighting_layout),
            ],
            immediate_size: 0,
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("stage-shadow-layout"),
                bind_group_layouts: &[Some(&shadow_frame_layout), Some(&draw_layout)],
                immediate_size: 0,
            });
        let background_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("stage-background-layout"),
                bind_group_layouts: &[Some(&frame_layout), None, None, Some(&lighting_layout)],
                immediate_size: 0,
            });

        let mut scene_pipelines = Vec::new();
        let mut background_pipelines = Vec::new();
        for samples in SAMPLE_COUNTS {
            for blend in [false, true] {
                for cull_back in [false, true] {
                    for flip in [false, true] {
                        scene_pipelines.push(scene_pipeline(
                            device,
                            &lit_module,
                            &scene_layout,
                            samples,
                            blend,
                            cull_back,
                            flip,
                        ));
                    }
                }
            }
            background_pipelines.push(background_pipeline(
                device,
                &background_module,
                &background_pipeline_layout,
                samples,
            ));
        }
        let shadow_pipeline = shadow_pipeline(device, &shadow_module, &shadow_pipeline_layout);

        let material_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("stage-material-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..wgpu::SamplerDescriptor::default()
        });
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("stage-shadow-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..wgpu::SamplerDescriptor::default()
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("stage-env-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });

        let defaults = [
            solid_texture(context, "stage-default-base-color", [255, 255, 255, 255])?,
            solid_texture(
                context,
                "stage-default-metallic-roughness",
                [255, 255, 255, 255],
            )?,
            solid_texture(context, "stage-default-normal", [128, 128, 255, 255])?,
            solid_texture(context, "stage-default-occlusion", [255, 255, 255, 255])?,
            solid_texture(context, "stage-default-emissive", [255, 255, 255, 255])?,
        ];
        let default_views = [
            defaults[0].view.clone(),
            defaults[1].view.clone(),
            defaults[2].view.clone(),
            defaults[3].view.clone(),
            defaults[4].view.clone(),
        ];
        let default_material = material_bind_group(
            device,
            &material_layout,
            &material_sampler,
            [
                &default_views[0],
                &default_views[1],
                &default_views[2],
                &default_views[3],
                &default_views[4],
            ],
        );

        let shadow_textures = ShadowTextures::new(context);
        let empty = create_empty_environment(context)?;
        let default_lighting = lighting_bind_group(
            device,
            &lighting_layout,
            &shadow_sampler,
            &env_sampler,
            &shadow_textures,
            &empty,
        );

        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(1));
        Ok(Self {
            frame_layout,
            draw_layout,
            shadow_frame_layout,
            material_layout,
            lighting_layout,
            draw_stride: DRAW_UNIFORM_SIZE.div_ceil(alignment) * alignment,
            shadow_frame_stride: SHADOW_FRAME_SIZE.div_ceil(alignment) * alignment,
            material_sampler,
            shadow_sampler,
            env_sampler,
            default_material,
            default_lighting,
            shadow_textures,
            default_views,
            _defaults: defaults,
            scene_pipelines,
            background_pipelines,
            shadow_pipeline,
        })
    }

    /// 按多重采样、混合、剔除与绕序取场景管线。
    pub fn scene_pipeline(
        &self,
        samples: u32,
        blend: bool,
        cull_back: bool,
        flip: bool,
    ) -> &wgpu::RenderPipeline {
        let sample_index = usize::from(samples == 4);
        let index = sample_index * 8
            + usize::from(blend) * 4
            + usize::from(cull_back) * 2
            + usize::from(flip);
        &self.scene_pipelines[index]
    }

    /// 按多重采样取背景管线。
    pub fn background_pipeline(&self, samples: u32) -> &wgpu::RenderPipeline {
        &self.background_pipelines[usize::from(samples == 4)]
    }

    pub fn frame_bind_group(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        uniform_bind_group(device, &self.frame_layout, buffer, FRAME_UNIFORM_SIZE)
    }

    pub fn draw_bind_group(&self, device: &wgpu::Device, buffer: &wgpu::Buffer) -> wgpu::BindGroup {
        uniform_bind_group(device, &self.draw_layout, buffer, DRAW_UNIFORM_SIZE)
    }

    pub fn shadow_frame_bind_group(
        &self,
        device: &wgpu::Device,
        buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        uniform_bind_group(device, &self.shadow_frame_layout, buffer, SHADOW_FRAME_SIZE)
    }

    /// 一个材质的五张贴图绑定组：基础色、金属粗糙度、法线、遮蔽、自发光。
    pub fn material_bind_group(
        &self,
        device: &wgpu::Device,
        views: [&wgpu::TextureView; MATERIAL_SLOTS],
    ) -> wgpu::BindGroup {
        material_bind_group(device, &self.material_layout, &self.material_sampler, views)
    }

    /// 一套环境贴图加阴影贴图的光照资源绑定组。
    pub fn lighting_bind_group(
        &self,
        device: &wgpu::Device,
        environment: &GpuEnvironment,
    ) -> wgpu::BindGroup {
        lighting_bind_group(
            device,
            &self.lighting_layout,
            &self.shadow_sampler,
            &self.env_sampler,
            &self.shadow_textures,
            environment,
        )
    }
}

/// 1×1 的纯色纹理，用作缺贴图时的默认值。
fn solid_texture(context: &GpuContext, label: &str, rgba: [u8; 4]) -> Result<GpuTexture> {
    create_texture(
        context,
        label,
        &ImageData {
            name: None,
            width: 1,
            height: 1,
            rgba: rgba.to_vec(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::super::shadow::{
        POINT_SHADOW_SIZE, POINT_SHADOW_SLOTS, SHADOW_MAP_SIZE, SHADOW_MAP_SLOTS,
    };
    use super::*;

    #[test]
    fn shader_sources_are_embedded() {
        assert!(LIT_SHADER.contains("fn fs_main"));
        assert!(SHADOW_SHADER.contains("fn vs_shadow"));
        assert!(BACKGROUND_SHADER.contains("fn fs_background"));
    }

    #[test]
    fn shadow_layer_counts_match_the_slots() {
        assert_eq!(POINT_SHADOW_SLOTS * 6, 12);
        assert_eq!(SHADOW_MAP_SLOTS, 4);
        assert_eq!(SHADOW_MAP_SIZE, 1024);
        assert_eq!(POINT_SHADOW_SIZE, 512);
    }

    #[test]
    fn sample_counts_are_one_and_four() {
        assert_eq!(SAMPLE_COUNTS, [1, 4]);
    }

    #[test]
    fn shaders_stay_within_four_bind_groups() {
        for source in [LIT_SHADER, SHADOW_SHADER, BACKGROUND_SHADER] {
            for (index, _) in source.match_indices("@group(") {
                let rest = &source[index + "@group(".len()..];
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                let group: u32 = digits.parse().expect("绑定组号应是数字");
                assert!(group <= 3, "着色器用到了第 {group} 组绑定，超过设备上限 4");
            }
        }
    }
}
