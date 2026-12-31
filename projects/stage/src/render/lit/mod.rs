//! 光照路径的编排：阴影通道 → 不透明与镂空 → 背景 → 混合透明 → 多重采样解析 → 读回。
//!
//! 光照路径只在场景带灯光或环境配置时启用；没有灯光配置的场景继续走 P1 的
//! 无光照管线，画面逐像素不变（见 scene_render::render_scene 的分派）。
//!
//! 支持范围（渲染报告里逐项计数）：
//!
//! - 一次最多 8 盏启用的手动灯参与照明，超出上限的手动灯不照明并计数；
//! - 合成昼夜光使用独立保留的第 9 个 uniform 槽位，不替换也不挤占手动灯；
//! - 方向光与聚光共用 4 张阴影贴图，点光最多 2 盏；
//! - 超出阴影槽位的灯不投射阴影，仍参与照明并计数；
//! - 阴影通道不剔除、不做镂空测试，混合透明材质不投影；
//! - 混合透明按对象由远到近排序，不写深度。

mod descriptors;
mod draw;
mod env;
mod layouts;
mod pipelines;
mod shadow;
mod uniforms;

use anyhow::{Result, ensure};
use glam::Mat4;

use crate::{
    camera::Camera,
    environment::{FrameLighting, LightFrame},
    scene::SceneSnapshot,
};

use super::{
    device::GpuContext,
    gpu_asset::create_buffer,
    offscreen::{Frame, TARGET_FORMAT, validate_size},
    pipeline::DEPTH_FORMAT,
    readback::Readback,
    resources::{GpuEnvironmentEntry, SceneResources},
    scene_render::{RenderOptions, RenderStats},
};

pub use env::{GpuEnvironment, create_environment};
pub use pipelines::{LitPipelines, SAMPLE_COUNTS};
pub use shadow::{POINT_SHADOW_SIZE, POINT_SHADOW_SLOTS, SHADOW_MAP_SIZE, SHADOW_MAP_SLOTS};

use draw::{LitDraw, LitDraws, collect_lit_draws};
use shadow::{ShadowPlan, ShadowSlot, plan_shadows};
use uniforms::{
    DrawInputs, FrameInputs, LightUniform, MAX_UNIFORM_LIGHTS, draw_bytes, frame_bytes,
};

/// 光照路径的计数口径。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LitStats {
    /// 参与照明的灯数。
    pub lights: usize,
    /// 启用但超出上限、未参与照明的灯数。
    pub lights_dropped: usize,
    /// 分到阴影槽位的灯数。
    pub shadow_lights: usize,
    /// 阴影通道数（点光每盏六个面）。
    pub shadow_passes: usize,
    /// 想投影但没有分到槽位的灯数。
    pub shadow_dropped: usize,
    pub opaque_draws: usize,
    pub mask_draws: usize,
    pub blend_draws: usize,
    /// 是否上传了环境图。
    pub environment: bool,
    pub samples: u32,
}

/// 选手动灯（受 `max_lights` 上限截断）与独立昼夜槽位，返回参与照明的灯和丢弃数。
fn select_active_lights(lighting: &FrameLighting) -> (Vec<LightFrame>, usize) {
    let manual_cap = lighting.max_lights.clamp(1, MAX_UNIFORM_LIGHTS - 1);
    let mut active = Vec::new();
    let mut dropped = 0usize;
    for light in lighting
        .manual_lights()
        .iter()
        .filter(|light| light.enabled)
    {
        if active.len() < manual_cap {
            active.push(light.clone());
        } else {
            dropped += 1;
        }
    }
    if let Some(daylight) = lighting.daylight_light().filter(|light| light.enabled) {
        active.push(daylight.clone());
    }
    (active, dropped)
}

/// 绘制整个场景的光照画面并读回。
#[allow(clippy::too_many_arguments)]
pub fn render_lit(
    context: &GpuContext,
    lit: &LitPipelines,
    resources: &SceneResources,
    snapshot: &SceneSnapshot,
    camera: &Camera,
    width: u32,
    height: u32,
    options: &RenderOptions,
    lighting: &FrameLighting,
) -> Result<(Frame, RenderStats)> {
    validate_size(width, height, context.max_texture_dimension_2d)?;
    camera.validate()?;
    let samples = options.sample_count;
    ensure!(
        SAMPLE_COUNTS.contains(&samples),
        "光照路径只支持 1 或 4 倍多重采样，收到 {samples}"
    );

    let draws = collect_lit_draws(
        context,
        lit,
        resources,
        snapshot,
        camera,
        options.reverse_order,
    )?;

    // 手动灯仍受 max_lights（最多 8 盏）限制；合成昼夜光使用独立保留槽位。
    let (active, lights_dropped) = select_active_lights(lighting);
    let plan = plan_shadows(&active, &snapshot.bounds);
    let lights: Vec<LightUniform> = active
        .iter()
        .enumerate()
        .map(|(index, light)| {
            let shadow = match plan.slots[index] {
                Some(ShadowSlot::Map {
                    layer,
                    matrix,
                    near,
                    far,
                }) => Some((layer, matrix, near, far)),
                Some(ShadowSlot::Point {
                    base_layer,
                    near,
                    far,
                }) => Some((base_layer, Mat4::IDENTITY, near, far)),
                None => None,
            };
            LightUniform::new(light, shadow)
        })
        .collect();

    let environment = match &lighting.image {
        Some(image) => Some(resources.insert_environment(context, lit, image)?),
        None => None,
    };

    let frame = frame_bytes(&FrameInputs {
        camera,
        lighting,
        lights: &lights,
        env_present: environment.is_some(),
        specular_max_lod: environment.as_ref().map_or(0.0, |entry| {
            entry.gpu.specular_levels.saturating_sub(1) as f32
        }),
    });
    let frame_buffer = create_buffer(
        context,
        "stage-lit-frame-uniform",
        &frame,
        wgpu::BufferUsages::UNIFORM,
    )?;
    let frame_group = lit.frame_bind_group(&context.device, &frame_buffer);
    let draw_group = build_draw_group(context, lit, &draws)?;
    let shadow_frame_group = build_shadow_frame_group(context, lit, &plan)?;

    let targets = LitTargets::create(context, width, height, samples);
    let readback = Readback::create(context, width, height)?;

    let mut encoder = context
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("stage-lit"),
        });
    encode_shadow_passes(
        &mut encoder,
        lit,
        &plan,
        &draws,
        shadow_frame_group.as_ref(),
        draw_group.as_ref(),
    );
    encode_main_pass(
        &mut encoder,
        lit,
        &targets,
        options.clear_color,
        samples,
        &draws,
        &frame_group,
        draw_group.as_ref(),
        environment.as_deref(),
        lighting.background.enabled && environment.is_some(),
    );
    readback.encode_copy(&mut encoder, targets.readback_texture());
    context.queue.submit([encoder.finish()]);
    let rgba = readback.read(context)?;

    let stats = RenderStats {
        instances: snapshot.instances.len(),
        visible_instances: snapshot
            .instances
            .iter()
            .filter(|instance| instance.visible)
            .count(),
        draw_calls: draws.all.len(),
        triangles: draws.all.iter().map(|draw| draw.triangles).sum(),
        lit: Some(LitStats {
            lights: lights.len(),
            lights_dropped,
            shadow_lights: plan.slots.iter().flatten().count(),
            shadow_passes: plan.passes.len(),
            shadow_dropped: plan.dropped,
            opaque_draws: draws.opaque(),
            mask_draws: draws.mask,
            blend_draws: draws.blend,
            environment: environment.is_some(),
            samples,
        }),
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

/// 把全部绘制项的 uniform 拼成按 stride 对齐的缓冲并建立绑定组。
fn build_draw_group(
    context: &GpuContext,
    lit: &LitPipelines,
    draws: &LitDraws<'_>,
) -> Result<Option<wgpu::BindGroup>> {
    if draws.all.is_empty() {
        return Ok(None);
    }
    let stride = usize::try_from(lit.draw_stride).unwrap_or(0);
    let mut bytes = vec![0u8; draws.all.len() * stride];
    for (index, draw) in draws.all.iter().enumerate() {
        let values = draw_bytes(&DrawInputs {
            model: draw.model,
            normal_matrix: draw.normal_matrix,
            determinant_sign: draw.determinant_sign,
            material: &draw.material,
            has_tangents: draw.has_tangents,
        });
        let offset = index * stride;
        bytes[offset..offset + values.len()].copy_from_slice(&values);
    }
    let buffer = create_buffer(
        context,
        "stage-lit-draw-uniform",
        &bytes,
        wgpu::BufferUsages::UNIFORM,
    )?;
    Ok(Some(lit.draw_bind_group(&context.device, &buffer)))
}

/// 把每个阴影通道的视图投影矩阵拼成按 stride 对齐的缓冲并建立绑定组。
fn build_shadow_frame_group(
    context: &GpuContext,
    lit: &LitPipelines,
    plan: &ShadowPlan,
) -> Result<Option<wgpu::BindGroup>> {
    if plan.passes.is_empty() {
        return Ok(None);
    }
    let stride = usize::try_from(lit.shadow_frame_stride).unwrap_or(0);
    let mut bytes = vec![0u8; plan.passes.len() * stride];
    for (index, pass) in plan.passes.iter().enumerate() {
        let mut cursor = index * stride;
        for value in pass.view_proj.to_cols_array() {
            bytes[cursor..cursor + 4].copy_from_slice(&value.to_le_bytes());
            cursor += 4;
        }
    }
    let buffer = create_buffer(
        context,
        "stage-shadow-frame-uniform",
        &bytes,
        wgpu::BufferUsages::UNIFORM,
    )?;
    Ok(Some(lit.shadow_frame_bind_group(&context.device, &buffer)))
}

/// 逐层录阴影通道：清深度后把所有不透明与镂空绘制项写进该层。
fn encode_shadow_passes(
    encoder: &mut wgpu::CommandEncoder,
    lit: &LitPipelines,
    plan: &ShadowPlan,
    draws: &LitDraws<'_>,
    shadow_frame_group: Option<&wgpu::BindGroup>,
    draw_group: Option<&wgpu::BindGroup>,
) {
    let (Some(frame_group), Some(draw_group)) = (shadow_frame_group, draw_group) else {
        return;
    };
    for (pass_index, shadow) in plan.passes.iter().enumerate() {
        let view = lit.shadow_textures.layer_view(shadow.point, shadow.layer);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("stage-shadow-pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..wgpu::RenderPassDescriptor::default()
        });
        pass.set_pipeline(&lit.shadow_pipeline);
        let frame_offset = u32::try_from(pass_index as u64 * lit.shadow_frame_stride).unwrap_or(0);
        pass.set_bind_group(0, frame_group, &[frame_offset]);
        for (index, draw) in draws.all.iter().enumerate() {
            // 混合透明材质不投影：玻璃不应在背后留下整块阴影。
            if draw.blend {
                continue;
            }
            pass.set_bind_group(1, draw_group, &[draw_offset(lit, index)]);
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
}

/// 录主通道：不透明与镂空 → 背景 → 混合透明，最后由多重采样解析到读回目标。
#[allow(clippy::too_many_arguments)]
fn encode_main_pass(
    encoder: &mut wgpu::CommandEncoder,
    lit: &LitPipelines,
    targets: &LitTargets,
    clear_color: [f64; 4],
    samples: u32,
    draws: &LitDraws<'_>,
    frame_group: &wgpu::BindGroup,
    draw_group: Option<&wgpu::BindGroup>,
    environment: Option<&GpuEnvironmentEntry>,
    draw_background: bool,
) {
    let [r, g, b, a] = clear_color;
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("stage-lit-pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &targets.color_view,
            depth_slice: None,
            resolve_target: targets.resolve_view.as_ref(),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                store: if targets.resolve_view.is_some() {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &targets.depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..wgpu::RenderPassDescriptor::default()
    });

    if let Some(draw_group) = draw_group {
        set_scene_groups(&mut pass, lit, frame_group, environment);
        for &index in &draws.order[..draws.solid()] {
            record_draw(
                &mut pass,
                lit,
                samples,
                draw_group,
                &draws.all[index],
                index,
            );
        }
    }

    if let Some(entry) = environment.filter(|_| draw_background) {
        pass.set_pipeline(lit.background_pipeline(samples));
        pass.set_bind_group(0, frame_group, &[]);
        pass.set_bind_group(3, &entry.group, &[]);
        pass.draw(0..3, 0..1);
    }

    if let Some(draw_group) = draw_group {
        set_scene_groups(&mut pass, lit, frame_group, environment);
        for &index in &draws.order[draws.solid()..] {
            record_draw(
                &mut pass,
                lit,
                samples,
                draw_group,
                &draws.all[index],
                index,
            );
        }
    }
}

/// 场景管线共用的一组绑定：帧与光照资源（阴影加环境）。
fn set_scene_groups(
    pass: &mut wgpu::RenderPass<'_>,
    lit: &LitPipelines,
    frame_group: &wgpu::BindGroup,
    environment: Option<&GpuEnvironmentEntry>,
) {
    pass.set_bind_group(0, frame_group, &[]);
    match environment {
        Some(entry) => pass.set_bind_group(3, &entry.group, &[]),
        None => pass.set_bind_group(3, &lit.default_lighting, &[]),
    }
}

fn draw_offset(lit: &LitPipelines, index: usize) -> u32 {
    u32::try_from(index as u64 * lit.draw_stride).unwrap_or(0)
}

fn record_draw(
    pass: &mut wgpu::RenderPass<'_>,
    lit: &LitPipelines,
    samples: u32,
    draw_group: &wgpu::BindGroup,
    draw: &LitDraw<'_>,
    index: usize,
) {
    pass.set_pipeline(lit.scene_pipeline(samples, draw.blend, draw.cull_back, draw.flip));
    pass.set_bind_group(1, draw_group, &[draw_offset(lit, index)]);
    pass.set_bind_group(2, draw.material_group, &[]);
    pass.set_vertex_buffer(0, draw.vertex_buffer.slice(..));
    match draw.index_buffer {
        Some(index_buffer) => {
            pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..draw.index_count, 0, 0..1);
        }
        None => pass.draw(0..draw.vertex_count, 0..1),
    }
}

fn create_target(
    context: &GpuContext,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    samples: u32,
) -> wgpu::Texture {
    context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

/// 光照路径的离屏目标：颜色、深度与多重采样解析目标。
struct LitTargets {
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    resolve: Option<wgpu::Texture>,
    resolve_view: Option<wgpu::TextureView>,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

impl LitTargets {
    fn create(context: &GpuContext, width: u32, height: u32, samples: u32) -> Self {
        let color_usage = if samples > 1 {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        } else {
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC
        };
        let color = create_target(
            context,
            "stage-lit-color",
            width,
            height,
            TARGET_FORMAT,
            color_usage,
            samples,
        );
        let depth = create_target(
            context,
            "stage-lit-depth",
            width,
            height,
            DEPTH_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            samples,
        );
        let (resolve, resolve_view) = if samples > 1 {
            let texture = create_target(
                context,
                "stage-lit-resolve",
                width,
                height,
                TARGET_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                1,
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            (Some(texture), Some(view))
        } else {
            (None, None)
        };
        Self {
            color_view: color.create_view(&wgpu::TextureViewDescriptor::default()),
            color,
            resolve_view,
            resolve,
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            _depth: depth,
        }
    }

    /// 读回用的单采样颜色纹理。
    fn readback_texture(&self) -> &wgpu::Texture {
        self.resolve.as_ref().unwrap_or(&self.color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{environment::LocalTimeSample, scene::interpret};
    use serde_json::json;

    fn manual_lights(count: usize) -> serde_json::Value {
        json!(
            (0..count)
                .map(|index| json!({
                    "id": format!("lamp-{index}"),
                    "kind": "point",
                    "color": [1.0, 0.8, 0.6],
                    "intensity": 1.0,
                    "position": [index as f32 * 0.5, 2.0, 0.0],
                    "range": 8.0,
                    "cast_shadow": false
                }))
                .collect::<Vec<_>>()
        )
    }

    fn lighting_at(count: usize, daylight: bool) -> FrameLighting {
        let config = interpret(
            &manual_lights(count),
            &json!({"daylight": {"enabled": daylight, "preset": "demo_cycle"}}),
        );
        let sample = LocalTimeSample::parse("06:30").unwrap();
        crate::environment::resolve_lighting_at(&config, None, Some(&sample))
    }

    #[test]
    fn eight_manual_lights_and_daylight_occupy_nine_slots_without_dropping() {
        let lighting = lighting_at(8, true);
        assert_eq!(lighting.lights.len(), 9);
        let (active, dropped) = select_active_lights(&lighting);
        assert_eq!(dropped, 0);
        assert_eq!(active.len(), 9);
        for index in 0..8 {
            assert_eq!(active[index].id, format!("lamp-{index}"));
            assert_eq!(active[index], lighting.lights[index]);
        }
        assert_eq!(active[8].id, "daylight");
        assert_eq!(active[8], lighting.lights[8]);
    }

    #[test]
    fn manual_lights_over_limit_stay_dropped_and_daylight_keeps_its_slot() {
        let lighting = lighting_at(10, true);
        let (active, dropped) = select_active_lights(&lighting);
        assert_eq!(dropped, 2);
        assert_eq!(active.len(), 9);
        for index in 0..8 {
            assert_eq!(active[index].id, format!("lamp-{index}"));
        }
        assert_eq!(active[8].id, "daylight");
        assert!(
            active
                .iter()
                .all(|light| light.id != "lamp-8" && light.id != "lamp-9")
        );

        let manual_only = lighting_at(10, false);
        let (active, dropped) = select_active_lights(&manual_only);
        assert_eq!(dropped, 2);
        assert_eq!(active.len(), 8);
    }
}
