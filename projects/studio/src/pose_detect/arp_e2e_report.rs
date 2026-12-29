//! `--arp-e2e` 的导出 GLB 回读统计：关节表、身体部件逐顶点权重检查与位置对齐。

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use glam::Vec3;
use gltf::Gltf;
use serde_json::{json, Value};

use super::arp_rig::ArpRigDetailed;
use crate::loader::LoadedCharacter;

struct MeshRows {
    positions: Vec<[f32; 3]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
}

fn read_rows(primitive: gltf::Primitive<'_>, blob: Option<&[u8]>) -> Result<MeshRows> {
    let reader = primitive.reader(|_| blob);
    let positions: Vec<[f32; 3]> = reader
        .read_positions()
        .context("缺少 POSITION")?
        .collect();
    let joints: Vec<[u16; 4]> = reader
        .read_joints(0)
        .context("缺少 JOINTS_0")?
        .into_u16()
        .collect();
    let weights: Vec<[f32; 4]> = reader
        .read_weights(0)
        .context("缺少 WEIGHTS_0")?
        .into_f32()
        .collect();
    ensure!(
        positions.len() == joints.len() && positions.len() == weights.len(),
        "GLB 网格顶点属性数量不一致：POSITION {} / JOINTS {} / WEIGHTS {}",
        positions.len(),
        joints.len(),
        weights.len()
    );
    Ok(MeshRows {
        positions,
        joints,
        weights,
    })
}

#[derive(Default)]
struct BodyTotals {
    vertices: usize,
    weight_sum_max_delta: f32,
    non_finite_weights: usize,
    negative_weights: usize,
    zero_sum_rows: usize,
    out_of_range_joints: usize,
    max_joint: u16,
    max_influences: usize,
    histogram: [usize; 5],
    single_root_rows: usize,
    position_max_delta: f32,
    used_joints: BTreeSet<usize>,
}

impl BodyTotals {
    fn add(&mut self, rows: &MeshRows, arp_count: usize, root: Option<usize>, expected: &[Vec3]) {
        for (local, ((position, joints), weights)) in rows
            .positions
            .iter()
            .zip(&rows.joints)
            .zip(&rows.weights)
            .enumerate()
        {
            let index = self.vertices + local;
            if let Some(sha) = expected.get(index) {
                let glb = Vec3::new(sha.x, sha.z, -sha.y);
                let got = Vec3::from_array(*position);
                let delta = (glb - got).abs().max_element();
                self.position_max_delta = self.position_max_delta.max(delta);
            }
            let sum: f32 = weights.iter().sum();
            if sum <= 0.0 {
                self.zero_sum_rows += 1;
            }
            self.weight_sum_max_delta = self.weight_sum_max_delta.max((sum - 1.0).abs());
            let mut influences = 0usize;
            for (slot, &weight) in weights.iter().enumerate() {
                if !weight.is_finite() {
                    self.non_finite_weights += 1;
                    continue;
                }
                if weight < 0.0 {
                    self.negative_weights += 1;
                }
                if weight > 0.0 {
                    influences += 1;
                    let joint = joints[slot] as usize;
                    self.max_joint = self.max_joint.max(joints[slot]);
                    self.used_joints.insert(joint);
                    if joint >= arp_count {
                        self.out_of_range_joints += 1;
                    }
                }
            }
            self.histogram[influences.min(4)] += 1;
            self.max_influences = self.max_influences.max(influences);
            if influences == 1
                && weights[0] == 1.0
                && root == Some(joints[0] as usize)
            {
                self.single_root_rows += 1;
            }
        }
        self.vertices += rows.positions.len();
    }
}

/// 回读导出 GLB，返回关节与身体权重统计（`json` 写入 E2E 报告）。
pub(super) fn glb_stats(
    path: &Path,
    detailed: &ArpRigDetailed,
    loaded: &LoadedCharacter,
) -> Result<Value> {
    let bytes = std::fs::read(path).with_context(|| format!("读取导出 GLB {}", path.display()))?;
    let doc = Gltf::from_slice(&bytes).context("导出 GLB 回读失败")?;
    let blob = doc.blob.as_deref();
    let skin = doc.skins().next().context("导出 GLB 缺少蒙皮")?;
    let joints: Vec<String> = skin
        .joints()
        .map(|node| node.name().unwrap_or("?").to_string())
        .collect();
    let arp_names: Vec<String> = detailed
        .outcome
        .rig
        .bones()
        .iter()
        .map(|bone| bone.name.clone())
        .collect();
    let arp_count = arp_names.len();
    ensure!(
        joints.len() >= arp_count,
        "导出皮肤关节 {} 少于变形骨 {}",
        joints.len(),
        arp_count
    );
    let arp_prefix_matches = joints[..arp_count] == arp_names[..];
    let root = arp_names.iter().position(|name| name == "root.x");
    let body_flags: Vec<bool> = loaded
        .parts
        .iter()
        .filter(|part| part.index_count > 0)
        .map(|part| part.is_body)
        .collect();
    let meshes: Vec<_> = doc.meshes().collect();
    ensure!(
        meshes.len() == body_flags.len(),
        "导出 mesh 数 {} 与部件数 {} 不一致",
        meshes.len(),
        body_flags.len()
    );
    let mut totals = BodyTotals::default();
    let mut body_meshes = 0usize;
    let mut non_body_meshes = 0usize;
    let mut non_body_vertices = 0usize;
    let expected = &loaded.body_mesh.positions;
    for (mesh, is_body) in meshes.iter().zip(&body_flags) {
        let primitive = mesh
            .primitives()
            .next()
            .context("导出 mesh 没有图元")?;
        let rows = read_rows(primitive, blob)?;
        if *is_body {
            body_meshes += 1;
            totals.add(&rows, arp_count, root, expected);
        } else {
            non_body_meshes += 1;
            non_body_vertices += rows.positions.len();
        }
    }
    ensure!(
        totals.vertices == expected.len(),
        "导出身体顶点数 {} 与身体网格 {} 不符",
        totals.vertices,
        expected.len()
    );
    let unused: Vec<&str> = arp_names
        .iter()
        .enumerate()
        .filter_map(|(index, name)| (!totals.used_joints.contains(&index)).then_some(name.as_str()))
        .collect();
    let histogram = json!({
        "0": totals.histogram[0],
        "1": totals.histogram[1],
        "2": totals.histogram[2],
        "3": totals.histogram[3],
        "4": totals.histogram[4],
    });
    Ok(json!({
        "file_bytes": bytes.len(),
        "joints": joints.len(),
        "arp_joints": arp_count,
        "legacy_joints": joints.len() - arp_count,
        "arp_prefix_matches_dump": arp_prefix_matches,
        "mesh_count": meshes.len(),
        "body_meshes": body_meshes,
        "non_body_meshes": non_body_meshes,
        "body": {
            "vertices": totals.vertices,
            "expected_vertices": expected.len(),
            "weight_sum_max_delta": totals.weight_sum_max_delta,
            "non_finite_weights": totals.non_finite_weights,
            "negative_weights": totals.negative_weights,
            "zero_sum_rows": totals.zero_sum_rows,
            "out_of_range_joints": totals.out_of_range_joints,
            "max_joint": totals.max_joint,
            "max_influences": totals.max_influences,
            "influence_histogram": histogram,
            "single_root_rows": totals.single_root_rows,
            "position_max_delta": totals.position_max_delta,
            "unused_bones": unused,
        },
        "non_body": { "meshes": non_body_meshes, "vertices": non_body_vertices },
    }))
}

use super::arp_rig::ArpRigSettings;
use model_core::arp::body_export::{MAX_INFLUENCES, SKIN_NAME};
use model_core::arp::body_source::BodyPreparation;

/// E2E 检测/侧车阶段的摘要（写报告与检查用）。
pub(super) struct FinishInput {
    pub(super) merge_updated: usize,
    pub(super) merge_kept: usize,
    pub(super) landmarks: usize,
    pub(super) weak: Vec<String>,
    pub(super) sidecar_notes: Vec<String>,
    pub(super) face_note: String,
    pub(super) hand_notes: Vec<String>,
    pub(super) hand_failed: usize,
    pub(super) preview_bones: usize,
}

/// 与视口 ARP 面板（`viewport-render::service::arp_body_panel`）一致的预览报告文本。
pub(super) fn preview_texts(preparation: &BodyPreparation) -> (String, String) {
    let required = if preparation.missing.is_empty() {
        "导出必需骨：齐全".to_string()
    } else {
        format!("导出必需骨缺失：{}", preparation.missing.join("、"))
    };
    let skin_report = format!(
        "=== ARP 身体蒙皮（导出契约） ===\n蒙皮名：{SKIN_NAME}\n变形骨 {} 根\n每顶点最多 {MAX_INFLUENCES} 个权重（归一化）\n{required}\nHEAT_MAP 绑定与权重改进在导出 GLB 时执行，失败会直接报错，不回退旧流程。\n",
        preparation.deform_bones
    );
    (preparation.report(), skin_report)
}

/// 端到端验收检查（全部 true 才算通过）。
pub(super) fn build_checks(
    input: &FinishInput,
    fingers: bool,
    preparation: &BodyPreparation,
    arp_bones: usize,
    export_report: &Value,
    glb: &Value,
) -> Value {
    let weight_delta = glb["body"]["weight_sum_max_delta"].as_f64().unwrap_or(f64::NAN);
    let position_delta = glb["body"]["position_max_delta"].as_f64().unwrap_or(f64::NAN);
    json!({
        "hands_both": fingers && input.hand_failed == 0,
        "preview_ok": preparation.passed(),
        "dump_matches_preview": arp_bones == preparation.deform_bones,
        "export_no_missing": export_report["missingBones"] == json!([]),
        "export_arp_bones": export_report["arpBoneCount"].as_u64() == Some(arp_bones as u64),
        "glb_arp_prefix_matches": glb["arp_prefix_matches_dump"] == json!(true),
        "glb_body_vertices": glb["body"]["vertices"].as_u64() == glb["body"]["expected_vertices"].as_u64(),
        "glb_weights_normalized": weight_delta <= 1e-5,
        "glb_weights_clean": glb["body"]["non_finite_weights"] == json!(0)
            && glb["body"]["negative_weights"] == json!(0)
            && glb["body"]["zero_sum_rows"] == json!(0)
            && glb["body"]["out_of_range_joints"] == json!(0),
        "glb_positions_match": position_delta <= 1e-5,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_report(
    model: &Path,
    out: &Path,
    dump: Option<&Path>,
    input: &FinishInput,
    fingers: bool,
    preparation: &BodyPreparation,
    reports: (&str, &str),
    markers: (usize, usize, usize),
    settings: &ArpRigSettings,
    export_report: &Value,
    glb: &Value,
    checks: &Value,
) -> Value {
    json!({
        "model": model.to_string_lossy(),
        "out": out.to_string_lossy(),
        "dump": dump.map(|path| path.to_string_lossy().into_owned()),
        "settings": {
            "smart_depth": settings.smart_depth,
            "fingers_enable": settings.fingers_enable,
            "fingers_to_detect": settings.fingers_to_detect,
            "spine_count": settings.spine_count,
            "neck_count": settings.neck_count,
            "twist_count": settings.twist_count,
            "root_vertical": settings.root_vertical,
            "breast": settings.breast,
        },
        "detection": {
            "landmarks": input.landmarks,
            "updated": input.merge_updated,
            "kept_manual": input.merge_kept,
            "weak": input.weak,
            "intermediate_preview_bones": input.preview_bones,
            "sidecar_notes": input.sidecar_notes,
            "face": input.face_note,
            "hands": input.hand_notes,
            "hand_failed": input.hand_failed,
            "hands_both": fingers,
        },
        "arp": {
            "manual_markers": markers.0,
            "auto_markers": markers.1,
            "deform_bones": markers.2,
            "preview_deform_bones": preparation.deform_bones,
            "missing_required": preparation.missing,
            "summary_lines": preparation.summary_lines(),
            "rig_report": reports.0,
            "skin_report": reports.1,
        },
        "export": export_report,
        "glb": glb,
        "checks": checks,
    })
}

pub(super) fn write_json(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建目录 {}", parent.display()))?;
    }
    let text = serde_json::to_string_pretty(value).context("序列化 E2E 报告")?;
    std::fs::write(path, text).with_context(|| format!("写入 {}", path.display()))?;
    Ok(())
}
