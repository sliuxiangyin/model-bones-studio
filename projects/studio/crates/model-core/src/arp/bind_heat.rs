//! ARP 绑定 `HEAT_MAP` 引擎（阶段 3.2）：
//! `bind_prepare` 变形骨段（auto_rig.py 14231–14251）与 `parent_set(type='ARMATURE_AUTO')`
//! 骨热权重，复用 FaceIt 已移植的 Blender 骨热实现 `face::jaw_heat::auto_heat_columns`
//! （`selection_heat::auto_raw_columns`）。多段骨段端点复用 Blender rest 样条
//! `bbone_spline::rest_segment_points`；`split=true` 的 Split Parts 按连通块独立求解，
//! 再按 Blender `separate(LOOSE)+join` 顺序合成源网格做 `data_transfer(NEAREST)`。
//! 首期仅身体：面部/眼/舌/牙与下巴细化、optimize highres / preserve volume 等
//! 对象级步骤不在本模块。

use super::edit_rig::EditRig;
use super::split_order::loose_parts;
use super::twist_weights::TwistInputs;
use super::weight_improve::{BindImproveOptions, improve_weights};
use super::weight_mesh::{VGroupMesh, WeightMode};
use super::weight_transfer::{VertMapping, transfer_vgroup_weights};
use crate::face::jaw_heat;
use anyhow::{Context, Result, ensure};
use glam::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindHeatOptions {
    pub improve_hips: bool,
    pub improve_heels: bool,
}

impl Default for BindHeatOptions {
    fn default() -> Self {
        Self {
            improve_hips: true,
            improve_heels: true,
        }
    }
}

/// `bind_prepare` 变形骨结果：`use_deform` 骨顺序（Blender `data.bones`）与生效的改善开关。
#[derive(Clone, Debug)]
pub struct PreparedHeatBind {
    pub bones: Vec<(String, Vec3, Vec3)>,
    /// 与 `bones` 平行的 `bbone_segments`（>1 时 Blender 展开为多段热源）。
    pub bbone_segments: Vec<i32>,
    /// 与 `bones` 平行：多段骨世界坐标段端点（`segments+1` 个，rest bbone 样条）；单段为空。
    pub bbone_points: Vec<Vec<Vec3>>,
    pub improve_hips: bool,
    pub improve_heels: bool,
}

/// `bind_prepare` 变形骨段：`c_thigh_b` 启用变形（Improve Hips）、新建 `foot_heel_h` 脚跟骨。
/// 骨段按 armature 对象缩放 `rig_scale` 转到网格世界空间（Blender `parent_set(ARMATURE_AUTO)`）。
pub fn prepare_heat_bind(
    rig: &mut EditRig,
    rig_scale: f32,
    options: BindHeatOptions,
) -> PreparedHeatBind {
    prepare_heat_selection(rig, rig_scale, options, None)
}

pub(super) fn prepare_heat_selection(
    rig: &mut EditRig,
    rig_scale: f32,
    options: BindHeatOptions,
    selection: Option<&std::collections::BTreeSet<String>>,
) -> PreparedHeatBind {
    if let Some(picker) = rig.index_of("Picker") {
        rig.set_deform(picker, false);
    }
    let mut improve_hips = options.improve_hips;
    if improve_hips {
        for side in [".l", ".r"] {
            let name = format!("c_thigh_b{side}");
            let Some(idx) = rig.index_of(&name) else {
                continue;
            };
            if rig.bone(idx).deform {
                improve_hips = false;
                break;
            }
            rig.set_deform(idx, true);
        }
    }
    if options.improve_heels {
        for side in [".l", ".r"] {
            let Some(foot) = rig.index_of(&format!("foot{side}")) else {
                continue;
            };
            let Some(heel) = rig.index_of(&format!("foot_heel_ref{side}")) else {
                continue;
            };
            let (head, tail) = (rig.bone(foot).head, rig.bone(heel).head);
            let idx = rig.create_bone(&format!("foot_heel_h{side}"), true, false);
            rig.set_parent(idx, None);
            rig.set_connect(idx, false);
            rig.set_head(idx, head);
            rig.set_tail(idx, tail);
            rig.set_roll(idx, 0.0);
            rig.set_deform(idx, true);
        }
    }
    // ARP bind_prepare 14253–14256 filters after creating the helpers.
    if let Some(names) = selection {
        for i in 0..rig.bones().len() {
            if !names.contains(&rig.bone(i).name) {
                rig.set_deform(i, false);
            }
        }
    }
    let deform_idx: Vec<usize> = rig
        .bones()
        .iter()
        .enumerate()
        .filter(|(_, b)| b.deform)
        .map(|(i, _)| i)
        .collect();
    let bones = deform_idx
        .iter()
        .map(|&i| {
            let b = rig.bone(i);
            (b.name.clone(), b.head * rig_scale, b.tail * rig_scale)
        })
        .collect();
    let bbone_segments = deform_idx
        .iter()
        .map(|&i| rig.bone(i).bbone_segments)
        .collect();
    let bbone_points = deform_idx
        .iter()
        .map(|&i| {
            let segments = rig.bone(i).bbone_segments.clamp(1, 32) as usize;
            if segments > 1 {
                super::bbone_spline::rest_segment_points(rig, i, segments)
                    .into_iter()
                    .map(|p| p * rig_scale)
                    .collect()
            } else {
                Vec::new()
            }
        })
        .collect();
    PreparedHeatBind {
        bones,
        bbone_segments,
        bbone_points,
        improve_hips,
        improve_heels: options.improve_heels,
    }
}

/// Blender `heat_limit_weight`（meshlaplacian.cc）：<0.025 归零，<0.05 线性映射，否则原值。
fn heat_limit_weight(weight: f32) -> f32 {
    const START: f32 = 0.05;
    const END: f32 = 0.025;
    if weight < END {
        0.0
    } else if weight < START {
        (weight - END) / (START - END) * START
    } else {
        weight
    }
}

/// 一段展开热源所属的变形骨：`count` 个连续列（bbone 按 Blender bonelist 顺序倒序）。
struct SourceGroup {
    bone: usize,
    start: usize,
    count: usize,
    bbone: bool,
}

/// 按 `bbone_segments` 展开变形骨为 Blender bone list 顺序的热源段。
fn expand_sources<'a>(
    prepared: &'a PreparedHeatBind,
) -> (Vec<(&'a str, Vec3, Vec3)>, Vec<SourceGroup>) {
    let mut expanded = Vec::new();
    let mut groups = Vec::new();
    for (bone, (name, head, tail)) in prepared.bones.iter().enumerate() {
        let segments = prepared
            .bbone_segments
            .get(bone)
            .copied()
            .unwrap_or(1)
            .clamp(1, 32) as usize;
        let start = expanded.len();
        if segments > 1 {
            let points = &prepared.bbone_points[bone];
            for s in (0..segments).rev() {
                expanded.push((name.as_str(), points[s], points[s + 1]));
            }
        } else {
            expanded.push((name.as_str(), *head, *tail));
        }
        groups.push(SourceGroup {
            bone,
            start,
            count: segments,
            bbone: segments > 1,
        });
    }
    (expanded, groups)
}

/// 把一组的原始热解写入顶点组（单段 remap；多段正解 f32 累加、末段仅丢小值）。
fn write_group_weights(
    mesh: &mut VGroupMesh,
    name: &str,
    group: &SourceGroup,
    columns: &[Vec<f32>],
    n: usize,
) -> Result<()> {
    let index = mesh
        .group_index(name)
        .ok_or_else(|| anyhow::anyhow!("热扩散返回未知骨骼 {name}"))?;
    if group.bbone {
        let mut acc = vec![0.0f32; n];
        for column in &columns[group.start..group.start + group.count] {
            for (vert, &x) in column.iter().enumerate() {
                if x > 0.0 {
                    // Blender meshlaplacian.cc uses WEIGHT_ADD per B-Bone segment.
                    // WEIGHT_REPLACE for ordinary bones does not saturate here.
                    acc[vert] = (acc[vert] + x).min(1.0);
                }
            }
        }
        for (vert, &weight) in acc.iter().enumerate() {
            if heat_limit_weight(weight) > 0.0 {
                mesh.set_weight(vert, index, weight, WeightMode::Replace);
            }
        }
    } else {
        for (vert, &solution) in columns[group.start].iter().enumerate() {
            let weight = heat_limit_weight(solution);
            if weight > 0.0 {
                mesh.set_weight(vert, index, weight, WeightMode::Replace);
            }
        }
    }
    Ok(())
}

#[test]
fn bbone_add_saturates_but_single_replace_does_not() -> Result<()> {
    let mut mesh = VGroupMesh::new(vec![Vec3::ZERO]);
    mesh.new_group("segmented");
    mesh.new_group("single");
    let columns = [vec![0.8], vec![0.6], vec![1.2]];
    let multi = SourceGroup {
        bone: 0,
        start: 0,
        count: 2,
        bbone: true,
    };
    let single = SourceGroup {
        bone: 1,
        start: 2,
        count: 1,
        bbone: false,
    };
    write_group_weights(&mut mesh, "segmented", &multi, &columns, 1)?;
    write_group_weights(&mut mesh, "single", &single, &columns, 1)?;
    assert_eq!(mesh.memberships[0], vec![(0, 1.0), (1, 1.2)]);
    Ok(())
}

fn validate_heat_mesh(vertices: &[Vec3], triangles: &[[u32; 3]]) -> Result<()> {
    ensure!(
        !vertices.is_empty() && vertices.iter().all(|p| p.is_finite()),
        "绑定网格顶点无效"
    );
    ensure!(!triangles.is_empty(), "绑定网格缺少三角形");
    ensure!(
        triangles
            .iter()
            .flatten()
            .all(|&i| (i as usize) < vertices.len()),
        "绑定网格三角形越界"
    );
    Ok(())
}

/// `parent_set(type='ARMATURE_AUTO')`：Blender 骨热权重 → 顶点组（顺序 = 变形骨顺序）。
///
/// Blender `armature_skinning.cc` 按 `bbone_segments` 把变形骨重复加入 bone list，
/// 每段独立求解；单段骨写 `heat_limit_weight` 值，多段骨对正解 f32 求和并仅在
/// `heat_limit_weight(sum) <= 0` 时删除（保留未 remap 的总和）。
pub fn heat_weights(
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    prepared: &PreparedHeatBind,
) -> Result<VGroupMesh> {
    validate_heat_mesh(vertices, triangles)?;
    ensure!(!prepared.bones.is_empty(), "缺少变形骨");
    let (expanded, groups) = expand_sources(prepared);
    let columns = jaw_heat::auto_heat_columns(vertices, triangles, expanded)?;
    let n = vertices.len();
    let mut mesh = VGroupMesh::new(vertices.to_vec());
    for (name, _, _) in &prepared.bones {
        mesh.new_group(name);
    }
    for group in &groups {
        let name = &prepared.bones[group.bone].0;
        write_group_weights(&mut mesh, name, group, &columns, n)?;
    }
    Ok(mesh)
}

/// `_bind_to_rig` HEAT_MAP 单对象绑定：`split=true` 时模拟 `mesh.separate(type='LOOSE')`
/// 逐连通块独立骨热，按 Blender 分离+join 的顶点顺序拼成源网格，再执行
/// `data_transfer(vert_mapping='NEAREST')` 把最近源顶点权重写回原网格，使同位置重复顶点
/// 合并为同一源顶点权重（原版 data_transfer 用评估后坐标的浮点漂移打破等距平局，
/// 未复刻，见 3.7 验收记录）。
pub fn bind_mesh_heat(
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    prepared: &PreparedHeatBind,
    split: bool,
) -> Result<VGroupMesh> {
    validate_heat_mesh(vertices, triangles)?;
    ensure!(!prepared.bones.is_empty(), "缺少变形骨");
    if !split {
        return heat_weights(vertices, triangles, prepared);
    }
    let parts = loose_parts(vertices.len(), triangles);
    let mut source = VGroupMesh::new(Vec::with_capacity(vertices.len()));
    for (name, _, _) in &prepared.bones {
        source.new_group(name);
    }
    for (part_index, part) in parts.iter().enumerate() {
        let part_verts: Vec<Vec3> = part.vertices.iter().map(|&i| vertices[i]).collect();
        let part_mesh =
            heat_weights(&part_verts, &part.triangles, prepared).with_context(|| {
                format!(
                    "Split Parts 第 {part_index} 块（{} 顶点/{} 三角形）骨热失败",
                    part.vertices.len(),
                    part.triangles.len()
                )
            })?;
        let base = source.vertices.len();
        source.vertices.extend_from_slice(&part_verts);
        source
            .memberships
            .extend(std::iter::repeat_with(Vec::new).take(part_verts.len()));
        for (local, row) in part_mesh.memberships.iter().enumerate() {
            for &(group, weight) in row {
                if weight != 0.0 {
                    source.set_weight(base + local, group, weight, WeightMode::Replace);
                }
            }
        }
    }
    let mut mesh = VGroupMesh::new(vertices.to_vec());
    for (name, _, _) in &prepared.bones {
        mesh.new_group(name);
    }
    transfer_vgroup_weights(&source, &[], &mut mesh, VertMapping::Nearest)?;
    Ok(mesh)
}

/// `bind_improve_weights` 身体段（阶段 3.4），使用 `bind_prepare` 生效的 hips/heels 开关。
pub fn improve_bound_weights(
    mesh: &mut VGroupMesh,
    segments: &[(String, Vec3, Vec3)],
    twist_inputs: &TwistInputs,
    prepared: &PreparedHeatBind,
    smooth_twists: bool,
) -> Result<()> {
    let options = BindImproveOptions {
        smooth_twists,
        improve_hips: prepared.improve_hips,
        improve_heels: prepared.improve_heels,
    };
    improve_weights(mesh, segments, twist_inputs, &options).map_err(Into::into)
}
