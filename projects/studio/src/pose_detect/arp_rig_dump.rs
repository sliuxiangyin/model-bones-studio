//! `--arp-rig --dump <json>`：导出一次检测的输入（Pose/手部/下巴、手动与自动
//! 标记、身体网格）与输出（foot_dir、变形骨），供后台 Blender 原版 ARP 同输入对照。

use std::path::Path;

use anyhow::{bail, Context, Result};
use glam::Vec3;
use serde_json::{json, Map, Value};

use model_core::arp::body_markers::BodyMarkers;
use model_core::arp::deform_rig::DeformBone;
use model_core::arp::match_ref::initial_scale;
use model_core::arp::smart_skeleton::{ShouldersAlign, SpineShape};

use super::arp_rig::{ArpRigDetailed, ArpRigOptions};

/// 写出对照 JSON；数字保留 f32 原值，网格为 `body_mesh` 顶点与三角形。
pub fn write_dump(
    path: &Path,
    model: &Path,
    options: &ArpRigOptions,
    detailed: &ArpRigDetailed,
) -> Result<()> {
    let height = mesh_height(&detailed.vertices)?;
    let settings = &options.settings;
    let outcome = &detailed.outcome;
    let doc = json!({
        "model": model.to_string_lossy().to_string(),
        "settings": {
            "smart_depth": settings.smart_depth,
            "fingers_enable": settings.fingers_enable,
            "fingers_to_detect": settings.fingers_to_detect,
            "spine_count": settings.spine_count,
            "spine_shape": spine_shape(settings.spine_shape),
            "root_vertical": settings.root_vertical,
            "neck_count": settings.neck_count,
            "twist_count": settings.twist_count,
            "shoulders_align": shoulders_align(settings.shoulders_align),
            "breast": settings.breast,
            "detect_hands": options.detect_hands,
        },
        "mesh_height": height,
        "rig_scale": initial_scale(height),
        "pose_input": pose_input(detailed),
        "manual_markers": markers(&outcome.manual_markers),
        "auto_markers": markers(&outcome.auto_markers),
        "foot_dir": {
            "left": vec3(outcome.foot_dir[0]),
            "right": vec3(outcome.foot_dir[1]),
        },
        "weak": &outcome.weak,
        "hand_notes": &outcome.hand_notes,
        "mesh": {
            "vertices": detailed.vertices.iter().map(|v| vec3(*v)).collect::<Vec<_>>(),
            "triangles": detailed.triangles.iter().map(|t| json!([t[0], t[1], t[2]])).collect::<Vec<_>>(),
        },
        "bones": bones_json(detailed),
    });
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).with_context(|| format!("创建目录 {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(&doc).context("序列化 ARP 对照数据")?;
    std::fs::write(path, text).with_context(|| format!("写入 {}", path.display()))?;
    Ok(())
}

fn pose_input(detailed: &ArpRigDetailed) -> Value {
    let input = &detailed.input;
    let pose: Vec<Value> = input.pose.iter().map(|p| p.map(vec3).unwrap_or(Value::Null)).collect();
    let hand = |points: Option<[Vec3; 21]>| match points {
        Some(points) => Value::Array(points.iter().map(|p| vec3(*p)).collect()),
        None => Value::Null,
    };
    json!({
        "pose": pose,
        "hands": { "left": hand(input.hands[0]), "right": hand(input.hands[1]) },
        "chin": input.chin.map(vec3).unwrap_or(Value::Null),
        "head_tip": input.head_tip.map(vec3).unwrap_or(Value::Null),
    })
}

fn markers(markers: &BodyMarkers) -> Map<String, Value> {
    let mut map = Map::new();
    for name in markers.names() {
        if let Some(point) = markers.get(name) {
            map.insert(name.to_string(), vec3(point));
        }
    }
    map
}

fn bones_json(detailed: &ArpRigDetailed) -> Vec<Value> {
    let bones = detailed.outcome.rig.bones();
    bones.iter().map(|bone| bone_json(bones, bone)).collect()
}

fn bone_json(bones: &[DeformBone], bone: &DeformBone) -> Value {
    let parent = bone.parent.map(|index| bones[index].name.clone());
    json!({
        "name": bone.name,
        "parent": parent,
        "head": vec3(bone.head),
        "tail": vec3(bone.tail),
        "roll": bone.roll,
        "x_axis": vec3(bone.x_axis()),
        "z_axis": vec3(bone.z_axis()),
    })
}

fn vec3(point: Vec3) -> Value {
    json!([point.x, point.y, point.z])
}

fn mesh_height(vertices: &[Vec3]) -> Result<f32> {
    let Some(first) = vertices.first() else {
        bail!("身体网格没有顶点，无法写入 ARP 对照数据");
    };
    let (mut min_z, mut max_z) = (first.z, first.z);
    for vertex in vertices {
        min_z = min_z.min(vertex.z);
        max_z = max_z.max(vertex.z);
    }
    let height = max_z - min_z;
    if !height.is_finite() || height <= 1e-6 {
        bail!("身体网格高度无效（{height}）");
    }
    Ok(height)
}

fn spine_shape(shape: SpineShape) -> &'static str {
    match shape {
        SpineShape::Straight => "STRAIGHT",
        SpineShape::ModelFit => "MODEL_FIT",
        SpineShape::Arched => "ARCHED",
    }
}

fn shoulders_align(align: ShouldersAlign) -> &'static str {
    match align {
        ShouldersAlign::Straight => "STRAIGHT",
        ShouldersAlign::ModelFit => "MODEL_FIT",
        ShouldersAlign::Tilted => "TILTED",
    }
}
