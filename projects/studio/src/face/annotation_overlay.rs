//! 面部标注叠加出图（无头）。
//!
//! 视口里的标注叠加由 GPU pass 画：72 个面部地标点 + `face_connections()` 的
//! 连线；点色按区域（唇红、鼻/颊/颌绿…），C 档派生点带琥珀光晕，被网格挡住的
//! 点压暗。这里做离线版本——同一套点、同一套连线、同一套配色与遮挡规则，按当前
//! 摆位投影叠到人脸渲染上，用来核对标注几何本身，尤其是嘴角那一段是折角还是弧。
//!
//! 坐标：sidecar 里的地标是 SHA 空间（X 右、Y 后、Z 上），渲染相机在 GLB scene
//! 空间（X 右、Y 上、Z 前），投影前按 `sha_to_scene` 转一次——视口 GPU pass 用的
//! 也是这个转换（`viewport-render/src/backend/annotations.rs`）。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use image::RgbaImage;
use model_core::annotation::{face_annotation_points, lip_sides, AnnotationPoint, FaceRegion};

use super::shot::{render_face_frame, FaceShotOptions};

/// 视口帧缓冲宽度：叠加半径是像素值，换算到本次出图尺寸要用它。
const VIEWPORT_WIDTH: f32 = 1280.0;
/// 视口里面部标注点的半径（像素）。
const MARKER_RADIUS: f32 = 4.3;
/// 视口里面部连线的半宽（像素）。
const LINE_WIDTH: f32 = 1.6;
/// 参与叠加绘制的 FaceIt 骨网前缀：嘴、下巴、颊。
const RIG_BONE_PREFIXES: [&str; 3] = ["DEF-lip", "DEF-chin", "DEF-cheek"];

/// 叠加图参数。
pub struct AnnotationOverlayOptions {
    pub out_png: PathBuf,
    pub width: u32,
    pub height: u32,
    /// 画整个脸，不裁嘴部特写。
    pub whole_head: bool,
    /// 嘴部特写的留白倍率。
    pub margin: f32,
    /// 额外叠 FaceIt 骨网（嘴/下巴/颊的变形骨）。
    pub rig: bool,
}

/// 投影后的屏幕点。
#[derive(Clone, Copy)]
struct Projected {
    x: f32,
    y: f32,
    /// NDC 深度（与深度缓冲同一空间），用来做遮挡判断。
    depth: f32,
}

/// 画一张「人脸 + 当前标注叠加」的图。
pub fn render(model_path: &Path, options: &AnnotationOverlayOptions) -> Result<()> {
    let set = model_core::face::faceit::load_document(model_path)
        .context("读面部标注 sidecar 失败")?
        .context("没有面部标注 sidecar：先跑 --faceit-landmarks")?;
    let mut points = face_annotation_points(&set);
    lip_sides::append(model_path, &mut points)?;

    let shot = FaceShotOptions {
        out_png: options.out_png.clone(),
        width: options.width,
        height: options.height,
        ..FaceShotOptions::default()
    };
    let frame = render_face_frame(model_path, &shot, None)?;
    let mut image = RgbaImage::from_raw(options.width, options.height, frame.color)
        .context("渲染缓冲尺寸与请求的目标尺寸不符")?;
    let depth = &frame.depth;

    let scale = options.width as f32 / VIEWPORT_WIDTH;
    let projected: Vec<Option<Projected>> = points
        .iter()
        .map(|point| {
            if point.valid {
                project(
                    &frame.view_projection,
                    point.position,
                    options.width,
                    options.height,
                )
            } else {
                None
            }
        })
        .collect();

    // 地标下标 -> 点下标（连线按地标下标给）。
    let mut by_index: Vec<Option<usize>> = vec![None; lip_sides::COUNT];
    for (slot, point) in points.iter().enumerate() {
        if point.index < by_index.len() {
            by_index[point.index] = Some(slot);
        }
    }

    // 连线先画，点压在上面（与视口一致）。
    for (a, b) in lip_sides::connections(&by_index) {
        let (Some(ia), Some(ib)) = (
            by_index.get(a as usize).copied().flatten(),
            by_index.get(b as usize).copied().flatten(),
        ) else {
            continue;
        };
        let (Some(pa), Some(pb)) = (projected[ia], projected[ib]) else {
            continue;
        };
        let color = points[ia].color();
        draw_line(&mut image, depth, pa, pb, color, LINE_WIDTH * scale, 0.62);
    }

    // 点：光晕 + 实心圆心；派生点用琥珀光晕，人工改过的点加白心。
    for (slot, point) in points.iter().enumerate() {
        let Some(at) = projected[slot] else {
            continue;
        };
        let radius = MARKER_RADIUS * scale;
        let color = point.color();
        if point.derived {
            draw_disc(&mut image, depth, at, radius * 2.05, [255, 158, 64], 0.36);
        } else {
            draw_disc(&mut image, depth, at, radius * 1.55, color, 0.26);
        }
        draw_disc(&mut image, depth, at, radius, color, 0.95);
        if point.edited {
            draw_disc(&mut image, depth, at, radius * 0.42, [255, 255, 255], 0.92);
        }
    }

    // FaceIt 骨网（可选）：唇/下巴/颊的变形骨，颜色按侧别。
    let rig_bones = if options.rig {
        draw_rig(
            &mut image,
            depth,
            model_path,
            &frame.view_projection,
            options.width,
            options.height,
            scale,
        )?
    } else {
        0
    };

    // 嘴部特写：按唇区地标（含嘴角外侧）的投影包围盒裁。
    if !options.whole_head {
        if let Some((min_x, min_y, max_x, max_y)) = mouth_bbox(&points, &projected) {
            let pad_x = (max_x - min_x) * options.margin;
            let pad_y = (max_y - min_y) * options.margin;
            let x = (min_x - pad_x).max(0.0).floor() as u32;
            let y = (min_y - pad_y).max(0.0).floor() as u32;
            let width = ((max_x + pad_x).ceil() as i64 - x as i64).max(16) as u32;
            let height = ((max_y + pad_y).ceil() as i64 - y as i64).max(16) as u32;
            let width = width.min(options.width.saturating_sub(x));
            let height = height.min(options.height.saturating_sub(y));
            if width > 0 && height > 0 {
                image = image::imageops::crop_imm(&image, x, y, width, height).to_image();
            }
        }
    }

    if let Some(parent) = options.out_png.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    image
        .save(&options.out_png)
        .with_context(|| format!("failed to write {}", options.out_png.display()))?;
    println!(
        "annotation overlay -> {}（{} 个面部地标，{} 段骨）",
        options.out_png.display(),
        points.len(),
        rig_bones
    );
    Ok(())
}

/// 读摆好的骨网 sidecar（`<stem>_faceit_rig.json`）。
#[derive(serde::Deserialize)]
struct RigFile {
    bones: Vec<RigBone>,
}

#[derive(serde::Deserialize)]
struct RigBone {
    name: String,
    head: [f32; 3],
    tail: [f32; 3],
}

/// 叠 FaceIt 骨网：只画嘴/下巴/颊这批变形骨，颜色按侧别（与视口一致）。
fn draw_rig(
    image: &mut RgbaImage,
    depth: &[f32],
    model_path: &Path,
    view_projection: &Mat4,
    width: u32,
    height: u32,
    scale: f32,
) -> Result<usize> {
    let rig = load_rig(model_path)?;
    let mut drawn = 0usize;
    for bone in &rig.bones {
        if !RIG_BONE_PREFIXES
            .iter()
            .any(|prefix| bone.name.starts_with(prefix))
        {
            continue;
        }
        let (Some(a), Some(b)) = (
            project(view_projection, Vec3::from_array(bone.head), width, height),
            project(view_projection, Vec3::from_array(bone.tail), width, height),
        ) else {
            continue;
        };
        let color = rig_bone_color(&bone.name);
        draw_line(image, depth, a, b, color, 2.0 * scale, 0.9);
        drawn += 1;
    }
    Ok(drawn)
}

fn load_rig(model_path: &Path) -> Result<RigFile> {
    let path = crate::project::data_path(
        model_path,
        crate::project::Group::Rig,
        crate::project::files::FACEIT_RIG,
    )?;
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("读不到摆骨结果 {}：先跑 --faceit-rig", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("摆骨结果解析失败 {}", path.display()))
}

/// 骨段颜色：变形骨按侧别（`.L` 青、`.R` 粉、其余橙）。
fn rig_bone_color(name: &str) -> [u8; 3] {
    if name.contains(".L") {
        [90, 200, 255]
    } else if name.contains(".R") {
        [255, 115, 155]
    } else {
        [255, 200, 70]
    }
}

/// 唇区地标（含嘴角外侧）的投影包围盒。
fn mouth_bbox(
    points: &[AnnotationPoint],
    projected: &[Option<Projected>],
) -> Option<(f32, f32, f32, f32)> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (slot, point) in points.iter().enumerate() {
        let in_mouth = point.region == Some(FaceRegion::Lip) || point.name == "mouth_side";
        if !in_mouth {
            continue;
        }
        let Some(at) = projected[slot] else {
            continue;
        };
        min_x = min_x.min(at.x);
        min_y = min_y.min(at.y);
        max_x = max_x.max(at.x);
        max_y = max_y.max(at.y);
    }
    if !min_x.is_finite() || !max_x.is_finite() {
        return None;
    }
    Some((min_x, min_y, max_x, max_y))
}

/// SHA 空间点 -> GLB scene 空间点（视口的 GPU pass 用同一个转换）。
fn sha_to_scene(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.z, -point.y)
}

/// SHA 空间点 -> 像素坐标（被相机背面挡住或出画的点返回 None）。
fn project(
    view_projection: &Mat4,
    point: Vec3,
    width: u32,
    height: u32,
) -> Option<Projected> {
    let clip = view_projection * sha_to_scene(point).extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if !ndc.is_finite() || ndc.x.abs() > 1.3 || ndc.y.abs() > 1.3 {
        return None;
    }
    Some(Projected {
        x: (ndc.x * 0.5 + 0.5) * width as f32,
        y: (1.0 - (ndc.y * 0.5 + 0.5)) * height as f32,
        depth: ndc.z,
    })
}

/// 把一个颜色按 alpha 混到画布上；被网格挡住的点按视口规则压暗。
fn blend(
    image: &mut RgbaImage,
    depth: &[f32],
    x: i32,
    y: i32,
    color: [u8; 3],
    alpha: f32,
    marker_depth: f32,
) {
    if x < 0 || y < 0 || x >= image.width() as i32 || y >= image.height() as i32 {
        return;
    }
    let index = y as usize * image.width() as usize + x as usize;
    let scene_depth = depth.get(index).copied().unwrap_or(1.0);
    let occluded = marker_depth > scene_depth + 0.002;
    let factor = if occluded { 0.42 } else { 1.0 };
    let alpha = if occluded { alpha.max(0.5) } else { alpha };
    let dst = image.get_pixel(x as u32, y as u32);
    let mix = |source: u8, target: u8| -> u8 {
        (source as f32 * factor * alpha + target as f32 * (1.0 - alpha)).round().clamp(0.0, 255.0) as u8
    };
    image.put_pixel(
        x as u32,
        y as u32,
        image::Rgba([
            mix(color[0], dst[0]),
            mix(color[1], dst[1]),
            mix(color[2], dst[2]),
            255,
        ]),
    );
}

/// 软边圆点（视口里是 GPU 画的圆盘）。
fn draw_disc(
    image: &mut RgbaImage,
    depth: &[f32],
    at: Projected,
    radius: f32,
    color: [u8; 3],
    alpha: f32,
) {
    if radius <= 0.0 {
        return;
    }
    let span = radius.ceil() as i32;
    let cx = at.x.round() as i32;
    let cy = at.y.round() as i32;
    for dy in -span..=span {
        for dx in -span..=span {
            let distance = ((dx * dx + dy * dy) as f32).sqrt();
            let edge = 1.0 - smoothstep(radius - 0.5, radius + 0.5, distance);
            if edge <= 0.0 {
                continue;
            }
            blend(image, depth, cx + dx, cy + dy, color, alpha * edge, at.depth);
        }
    }
}

/// 软边线段（视口里连线取两端较深的那个深度，整段按它判遮挡）。
fn draw_line(
    image: &mut RgbaImage,
    depth: &[f32],
    a: Projected,
    b: Projected,
    color: [u8; 3],
    width: f32,
    alpha: f32,
) {
    let half = (width * 0.5).max(0.5);
    let min_x = a.x.min(b.x) - half - 1.0;
    let max_x = a.x.max(b.x) + half + 1.0;
    let min_y = a.y.min(b.y) - half - 1.0;
    let max_y = a.y.max(b.y) + half + 1.0;
    let segment_depth = a.depth.max(b.depth);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let length_sq = dx * dx + dy * dy;
    for py in min_y.floor() as i32..=max_y.ceil() as i32 {
        for px in min_x.floor() as i32..=max_x.ceil() as i32 {
            let sample_x = px as f32 + 0.5;
            let sample_y = py as f32 + 0.5;
            let t = if length_sq <= 1e-9 {
                0.0
            } else {
                ((sample_x - a.x) * dx + (sample_y - a.y) * dy) / length_sq
            };
            let t = t.clamp(0.0, 1.0);
            let cx = a.x + dx * t;
            let cy = a.y + dy * t;
            let distance = ((sample_x - cx).powi(2) + (sample_y - cy).powi(2)).sqrt();
            let edge = 1.0 - smoothstep(half - 0.5, half + 0.5, distance);
            if edge <= 0.0 {
                continue;
            }
            blend(image, depth, px, py, color, alpha * edge, segment_depth);
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if (edge1 - edge0).abs() < 1e-6 {
        return if value < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
