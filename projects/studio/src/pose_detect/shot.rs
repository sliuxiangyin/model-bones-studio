//! 全身离屏取景：给 Pose 检测准备一张"看得见整个人"的图。
//!
//! 复用视口自己的 WGPU 管线（与 `face::shot` 同一条路），所以检测看到的
//! 就是用户在视口里看到的几何。取景只画**主体身体部件**，不画头发与衣物：
//! 衣物会盖住手臂轮廓，MediaPipe 的检测先验是"裸体人体"。

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use glam::Vec3;

use crate::config::RUNTIME_JOINT_CAPACITY;
use crate::face_shot::FaceFrame;
use crate::loader::{LoadedCharacter, MeshPart, load_glb};
use crate::pose::PoseState;
use crate::render::backend::GpuRenderer;
use crate::render::camera::CameraState;

/// 与 `face::shot` 一致的竖直视场角（弧度）。
const FOV_Y: f32 = 45.0;
/// 留边：全身要留够余量，否则手脚贴边会被裁掉。
const DEFAULT_MARGIN: f32 = 1.12;

/// 全身取景参数。
#[derive(Debug, Clone)]
pub struct BodyShotOptions {
    pub width: u32,
    pub height: u32,
    /// 水平转角（弧度）。0 是正面。
    pub yaw: f32,
    pub pitch: f32,
    /// 取景留边系数。
    pub margin: f32,
}

impl Default for BodyShotOptions {
    fn default() -> Self {
        Self { width: 1024, height: 1024, yaw: 0.0, pitch: 0.0, margin: DEFAULT_MARGIN }
    }
}

/// 渲染一张全身图，返回颜色、深度与相机矩阵。
///
/// 坐标说明：渲染发生在 **GLB 的 Y-up 空间**，与 `face::shot` 一致；
/// 回投影得到的是 GLB 空间点，转 SHA 空间用 `face_bones::glb_point_to_sha`。
#[allow(dead_code)] // single-shot CLI helper; captures reuse `render_body_frame_with`.
pub fn render_body_frame(
    model_path: &Path,
    options: &BodyShotOptions,
) -> Result<FaceFrame> {
    Ok(body_shot(model_path, options)?.0)
}

pub(super) fn body_shot(model_path: &Path, options: &BodyShotOptions) -> Result<(FaceFrame, LoadedCharacter)> {
    let loaded = load_glb(model_path)
        .with_context(|| format!("failed to load {}", model_path.display()))?;
    let mut renderer = pollster::block_on(GpuRenderer::new_with_size(
        model_path,
        options.width,
        options.height,
    ))
    .context("failed to create the WGPU renderer for the body snapshot")?;
    Ok((render_body_frame_with(&mut renderer, &loaded, options)?, loaded))
}

/// 用已有渲染器渲染一张全身图。
///
/// 取景与 `render_body_frame` 相同，渲染器由调用方持有：手部烘焙要先渲染
/// 全身做人体检测、再渲染手部，共用一个渲染器省掉重复的贴图解码。
pub fn render_body_frame_with(
    renderer: &mut GpuRenderer,
    loaded: &LoadedCharacter,
    options: &BodyShotOptions,
) -> Result<FaceFrame> {
    let body: Vec<&MeshPart> = loaded.parts.iter().filter(|part| part.is_body).collect();
    if body.is_empty() {
        bail!("模型没有主体身体部件，无法取景");
    }

    // 只画身体：头发与衣物会干扰肢体轮廓的检测。
    renderer.set_visible_parts(&|node, primitive| {
        body.iter()
            .any(|part| part.node == node && part.primitive == primitive)
    });

    let (min, max) = bounds_of(&loaded.parts, &body);
    let aspect = options.width as f32 / options.height as f32;
    let center = (min + max) * 0.5;
    // GLB 是 Y-up：y 是高度，z 是深度（角色正面朝 +z）。
    let half_height = (max.y - min.y) * 0.5;
    let half_width = (max.x - min.x) * 0.5;
    let half_depth = (max.z - min.z) * 0.5;
    let needed = half_height.max(half_width / aspect) * options.margin;
    let distance = (needed / (FOV_Y.to_radians() * 0.5).tan()).max(half_depth * 2.0);
    let radius = distance / 3.2;

    let camera = CameraState {
        orthographic: false,
        yaw: options.yaw,
        pitch: options.pitch,
        zoom: 1.0,
        pan_x: 0.0,
        pan_y: 0.0,
    };
    let rest = PoseState::rest(RUNTIME_JOINT_CAPACITY);
    let frame = renderer.render_raw(camera, &rest, Some((center, radius)))?;

    let part_bounds = body
        .iter()
        .map(|part| {
            (
                part.node.clone(),
                part.primitive,
                part.index_count / 3,
                part.min,
                part.max,
            )
        })
        .collect();

    Ok(FaceFrame {
        color: frame.color,
        depth: frame.depth,
        view_projection: frame.view_projection,
        view_projection_inverse: frame.view_projection.inverse(),
        width: options.width,
        height: options.height,
        center,
        radius,
        distance,
        part_bounds,
    })
}

fn bounds_of(parts: &[MeshPart], body: &[&MeshPart]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for part in parts {
        let chosen = body
            .iter()
            .any(|chosen| chosen.node == part.node && chosen.primitive == part.primitive);
        if chosen {
            min = min.min(part.min);
            max = max.max(part.max);
        }
    }
    (min, max)
}
