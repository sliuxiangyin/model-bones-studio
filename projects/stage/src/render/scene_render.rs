//! 场景绘制：按快照遍历实例，写入每帧 uniform，带深度测试绘制并读回。
//!
//! 渲染层只读快照与资产，不改场景，也不写盘。绘制顺序默认按实例 ID 升序，
//! 反转顺序只改变遍历次序；不透明物体靠深度测试遮挡，结果不随顺序改变。
//!
//! 两条路径并存：选项里没有灯光配置时完全走 P1 的无光照管线，画面逐像素不变；
//! 带灯光或环境配置时转交光照路径（见 lit 模块）。

use anyhow::{Result, anyhow};
use glam::Mat4;

use crate::{
    camera::{Camera, OutputAspect, PixelRect},
    environment::FrameLighting,
    scene::SceneSnapshot,
};

use super::{
    device::GpuContext,
    gpu_asset::create_buffer,
    lit::{self, LitStats},
    offscreen::{CLEAR_COLOR, Frame, TARGET_FORMAT, compose_frame_in_rect, validate_size},
    pipeline::{DEPTH_FORMAT, DRAW_UNIFORM_SIZE, FRAME_UNIFORM_SIZE, ScenePipeline},
    readback::Readback,
    resources::SceneResources,
};

/// 一次绘制的选项。
#[derive(Debug, Clone, PartialEq)]
pub struct RenderOptions {
    /// 反转实例的绘制顺序。
    pub reverse_order: bool,
    pub clear_color: [f64; 4],
    /// 光照路径的灯光与环境；None 时完全走 P1 无光照路径。
    pub lighting: Option<FrameLighting>,
    /// 光照路径的多重采样数（1 或 4）；P1 路径忽略。
    pub sample_count: u32,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            reverse_order: false,
            clear_color: CLEAR_COLOR,
            lighting: None,
            sample_count: 1,
        }
    }
}

/// 一次绘制的计数口径：实例数按快照计，绘制调用按实际提交的图元计。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderStats {
    pub instances: usize,
    pub visible_instances: usize,
    pub draw_calls: usize,
    pub triangles: u64,
    /// 光照路径的计数；走 P1 无光照路径时为 None。
    pub lit: Option<LitStats>,
}

/// 一次绘制调用：已解析好的缓冲、绑定组与模型矩阵。
struct Draw<'a> {
    model: Mat4,
    base_color: [f32; 4],
    use_texture: bool,
    texture_group: &'a wgpu::BindGroup,
    vertex_buffer: &'a wgpu::Buffer,
    index_buffer: Option<&'a wgpu::Buffer>,
    vertex_count: u32,
    index_count: u32,
    triangles: u64,
}

/// 按快照展开绘制列表。资产未上传时返回带实例与资产 ID 的错误。
fn collect_draws<'a>(
    resources: &'a SceneResources,
    pipeline: &'a ScenePipeline,
    snapshot: &SceneSnapshot,
    reverse_order: bool,
) -> Result<Vec<Draw<'a>>> {
    let mut draws = Vec::new();
    let ordered: Box<dyn Iterator<Item = _>> = if reverse_order {
        Box::new(snapshot.instances.iter().rev())
    } else {
        Box::new(snapshot.instances.iter())
    };
    for instance in ordered {
        if !instance.visible {
            continue;
        }
        // 分组节点不引用资产，只提供层级与变换，不参与绘制。
        let Some(asset) = &instance.asset else {
            continue;
        };
        let loaded = resources.get(asset).ok_or_else(|| {
            anyhow!(
                "实例 {} 引用的资产 {} 尚未上传到 GPU",
                instance.id.as_str(),
                asset.as_str()
            )
        })?;
        for item in loaded.data.draw_items() {
            let primitive = &loaded.gpu().meshes[item.mesh][item.primitive];
            let material = primitive
                .material
                .and_then(|index| loaded.data.materials.get(index));
            let texture = material.and_then(|material| material.base_color_texture);
            draws.push(Draw {
                model: instance.world * item.world,
                base_color: material.map_or([1.0; 4], |material| material.base_color_factor),
                use_texture: texture.is_some(),
                texture_group: texture.map_or_else(
                    || pipeline.white_bind_group(),
                    |index| loaded.texture_group(index),
                ),
                vertex_buffer: &primitive.vertex_buffer,
                index_buffer: primitive.index_buffer.as_ref(),
                vertex_count: primitive.vertex_count,
                index_count: primitive.index_count,
                triangles: primitive.triangle_count,
            });
        }
    }
    Ok(draws)
}

/// 帧 uniform 字节：视图投影矩阵，列主序。
fn frame_bytes(camera: &Camera) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME_UNIFORM_SIZE as usize);
    for value in camera.view_projection().to_cols_array() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// 绘制 uniform 字节：模型矩阵、基础色因子与贴图开关。
fn draw_bytes(draw: &Draw<'_>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(DRAW_UNIFORM_SIZE as usize);
    for value in draw.model.to_cols_array() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in draw.base_color {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for value in [f32::from(draw.use_texture), 0.0, 0.0, 0.0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn create_target(
    context: &GpuContext,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// 一次绘制的离屏目标：颜色与深度。
struct Targets {
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    /// 只为让深度视图的来源纹理存活到本次绘制结束。
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

fn create_targets(context: &GpuContext, width: u32, height: u32) -> Targets {
    let color = create_target(
        context,
        "stage-scene-color",
        width,
        height,
        TARGET_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
    let depth = create_target(
        context,
        "stage-scene-depth",
        width,
        height,
        DEPTH_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
    Targets {
        color,
        color_view,
        _depth: depth,
        depth_view,
    }
}

/// 把全部绘制项的 uniform 拼成按 stride 对齐的缓冲并建立绑定组；没有绘制项时返回 None。
fn draw_bind_group(
    context: &GpuContext,
    pipeline: &ScenePipeline,
    draws: &[Draw<'_>],
) -> Result<Option<wgpu::BindGroup>> {
    if draws.is_empty() {
        return Ok(None);
    }
    let stride = usize::try_from(pipeline.draw_stride()).unwrap_or(0);
    let mut bytes = vec![0u8; draws.len() * stride];
    for (index, draw) in draws.iter().enumerate() {
        let offset = index * stride;
        let values = draw_bytes(draw);
        bytes[offset..offset + values.len()].copy_from_slice(&values);
    }
    let buffer = create_buffer(
        context,
        "stage-draw-uniform",
        &bytes,
        wgpu::BufferUsages::UNIFORM,
    )?;
    Ok(Some(pipeline.draw_bind_group(context, &buffer)))
}

/// 在已开始的渲染通道里按给定顺序提交全部绘制。
fn record_draws(
    pass: &mut wgpu::RenderPass<'_>,
    pipeline: &ScenePipeline,
    frame_group: &wgpu::BindGroup,
    draw_group: &wgpu::BindGroup,
    draws: &[Draw<'_>],
) {
    pass.set_pipeline(pipeline.pipeline());
    pass.set_bind_group(0, frame_group, &[]);
    let stride = pipeline.draw_stride();
    for (index, draw) in draws.iter().enumerate() {
        let offset = u32::try_from(index as u64 * stride).unwrap_or(0);
        pass.set_bind_group(1, draw_group, &[offset]);
        pass.set_bind_group(2, draw.texture_group, &[]);
        pass.set_vertex_buffer(0, draw.vertex_buffer.slice(..));
        match draw.index_buffer {
            Some(index_buffer) => {
                pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..draw.index_count, 0, 0..1);
            }
            None => pass.draw(0..draw.vertex_count, 0..1),
        }
    }
}

/// 录一遍渲染通道所需的输入。
struct FrameInputs<'a> {
    targets: &'a Targets,
    readback: &'a Readback,
    frame_group: &'a wgpu::BindGroup,
    draw_group: Option<&'a wgpu::BindGroup>,
    draws: &'a [Draw<'a>],
    clear_color: [f64; 4],
}

/// 录一遍渲染通道：清屏、绘制，再把颜色目标拷进回读缓冲并提交。
fn encode_frame(context: &GpuContext, pipeline: &ScenePipeline, inputs: &FrameInputs<'_>) {
    let [r, g, b, a] = inputs.clear_color;
    let mut encoder = context
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stage-scene"),
        });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stage-scene-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &inputs.targets.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &inputs.targets.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..wgpu::RenderPassDescriptor::default()
        });
        if let Some(draw_group) = inputs.draw_group {
            record_draws(
                &mut pass,
                pipeline,
                inputs.frame_group,
                draw_group,
                inputs.draws,
            );
        }
    }
    inputs
        .readback
        .encode_copy(&mut encoder, &inputs.targets.color);
    context.queue.submit([encoder.finish()]);
}

/// 绘制整个场景并读回。返回紧密排列的 RGBA8 帧与本次绘制计数。
///
/// 带灯光或环境配置时转交光照路径；否则走 P1 无光照路径。
#[allow(clippy::too_many_arguments)]
pub fn render_scene(
    context: &GpuContext,
    pipeline: &ScenePipeline,
    resources: &SceneResources,
    snapshot: &SceneSnapshot,
    camera: &Camera,
    width: u32,
    height: u32,
    options: &RenderOptions,
) -> Result<(Frame, RenderStats)> {
    if let Some(lighting) = &options.lighting {
        return lit::render_lit(
            context,
            pipeline.lit(),
            resources,
            snapshot,
            camera,
            width,
            height,
            options,
            lighting,
        );
    }
    validate_size(width, height, context.max_texture_dimension_2d)?;
    camera.validate()?;
    let draws = collect_draws(resources, pipeline, snapshot, options.reverse_order)?;

    let targets = create_targets(context, width, height);
    let readback = Readback::create(context, width, height)?;
    let frame_buffer = create_buffer(
        context,
        "stage-frame-uniform",
        &frame_bytes(camera),
        wgpu::BufferUsages::UNIFORM,
    )?;
    let frame_group = pipeline.frame_bind_group(context, &frame_buffer);
    let draw_group = draw_bind_group(context, pipeline, &draws)?;

    encode_frame(
        context,
        pipeline,
        &FrameInputs {
            targets: &targets,
            readback: &readback,
            frame_group: &frame_group,
            draw_group: draw_group.as_ref(),
            draws: &draws,
            clear_color: options.clear_color,
        },
    );
    let rgba = readback.read(context)?;

    let stats = RenderStats {
        instances: snapshot.instances.len(),
        visible_instances: snapshot
            .instances
            .iter()
            .filter(|instance| instance.visible)
            .count(),
        draw_calls: draws.len(),
        triangles: draws.iter().map(|draw| draw.triangles).sum(),
        lit: None,
    };
    Ok((
        Frame {
            width,
            height,
            rgba,
            padded_bytes_per_row: readback.padded_bytes_per_row(),
        },
        stats,
    ))
}

/// letterbox 黑边颜色（与深色编辑器背景协调，非场景清屏色）。
pub const LETTERBOX_COLOR: [u8; 4] = [12, 12, 14, 255];

/// 在视口画布中渲染场景：固定输出画幅时先按精确比例栅格化内框，再居中合成黑边。
#[allow(clippy::too_many_arguments)]
pub fn render_scene_in_viewport(
    context: &GpuContext,
    pipeline: &ScenePipeline,
    resources: &SceneResources,
    snapshot: &SceneSnapshot,
    camera: &Camera,
    viewport_width: u32,
    viewport_height: u32,
    output_aspect: Option<OutputAspect>,
    options: &RenderOptions,
) -> Result<(Frame, RenderStats)> {
    let mut camera = *camera;
    let rect = match output_aspect {
        Some(aspect) => {
            camera.aspect = aspect.ratio();
            camera.validate()?;
            PixelRect::fit_aspect(viewport_width, viewport_height, aspect)
        }
        None => {
            camera.validate()?;
            PixelRect::full(viewport_width, viewport_height)
        }
    };
    validate_size(rect.width, rect.height, context.max_texture_dimension_2d)?;
    let (inner, stats) = render_scene(
        context,
        pipeline,
        resources,
        snapshot,
        &camera,
        rect.width,
        rect.height,
        options,
    )?;
    if rect.is_full(viewport_width, viewport_height) {
        Ok((inner, stats))
    } else {
        let frame = compose_frame_in_rect(
            &inner,
            viewport_width,
            viewport_height,
            rect,
            LETTERBOX_COLOR,
        )?;
        Ok((frame, stats))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_bytes_are_column_major_view_projection() {
        let camera = Camera {
            position: glam::Vec3::new(0.0, 0.0, 5.0),
            target: glam::Vec3::ZERO,
            up: glam::Vec3::Y,
            fov_y_degrees: 60.0,
            aspect: 1.0,
            near: 0.1,
            far: 100.0,
        };
        let bytes = frame_bytes(&camera);
        assert_eq!(bytes.len(), FRAME_UNIFORM_SIZE as usize);
        let values: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        assert_eq!(values, camera.view_projection().to_cols_array().to_vec());
    }

    #[test]
    fn default_options_keep_the_p0_clear_color_and_the_unlit_path() {
        let options = RenderOptions::default();
        assert!(!options.reverse_order);
        assert_eq!(options.clear_color, CLEAR_COLOR);
        assert!(options.lighting.is_none());
        assert_eq!(options.sample_count, 1);
    }
}
