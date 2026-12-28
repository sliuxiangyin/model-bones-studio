//! ARP 绑定 `HEAT_MAP` 引擎（阶段 3.2）：
//! `bind_prepare` 变形骨段（auto_rig.py 14231–14251）与 `parent_set(type='ARMATURE_AUTO')`
//! 骨热权重，复用 FaceIt 已移植的 Blender 骨热实现 `face::jaw_heat::auto_heat_columns`
//! （`selection_heat::auto_raw_columns`）。多段骨段端点复用 Blender rest 样条
//! `bbone_spline::rest_segment_points`；`split=true` 的 Split Parts 按连通块独立求解。
//! 首期仅身体：面部/眼/舌/牙与下巴细化、optimize highres / preserve volume 等
//! 对象级步骤不在本模块。

use super::edit_rig::EditRig;
use super::twist_weights::TwistInputs;
use super::weight_improve::{improve_weights, BindImproveOptions};
use super::weight_mesh::{VGroupMesh, WeightMode};
use crate::face::jaw_heat;
use anyhow::{Result, ensure};
use glam::Vec3;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindHeatOptions {
    pub improve_hips: bool,
    pub improve_heels: bool,
}

impl Default for BindHeatOptions {
    fn default() -> Self {
        Self { improve_hips: true, improve_heels: true }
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
    let mut improve_hips = options.improve_hips;
    if improve_hips {
        for side in [".l", ".r"] {
            let name = format!("c_thigh_b{side}");
            let Some(idx) = rig.index_of(&name) else { continue };
            if rig.bone(idx).deform {
                improve_hips = false;
                break;
            }
            rig.set_deform(idx, true);
        }
    }
    if options.improve_heels {
        for side in [".l", ".r"] {
            let Some(foot) = rig.index_of(&format!("foot{side}")) else { continue };
            let Some(heel) = rig.index_of(&format!("foot_heel_ref{side}")) else { continue };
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
                    acc[vert] += x;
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

/// Blender `mesh.separate(type='LOOSE')` 连通块：每块的全局顶点（升序）与局部三角形。
fn loose_parts(
    vertex_count: usize,
    triangles: &[[u32; 3]],
) -> Vec<(Vec<usize>, Vec<[u32; 3]>)> {
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut parent: Vec<usize> = (0..vertex_count).collect();
    for tri in triangles {
        for pair in [[tri[0], tri[1]], [tri[0], tri[2]]] {
            let (a, b) = (find(&mut parent, pair[0] as usize), find(&mut parent, pair[1] as usize));
            if a != b {
                parent[b] = a;
            }
        }
    }
    let mut groups: BTreeMap<usize, (BTreeSet<usize>, Vec<[u32; 3]>)> = BTreeMap::new();
    for tri in triangles {
        let root = find(&mut parent, tri[0] as usize);
        let entry = groups.entry(root).or_default();
        for &i in tri {
            entry.0.insert(i as usize);
        }
        entry.1.push(*tri);
    }
    groups
        .into_values()
        .map(|(verts, tris)| {
            let verts: Vec<usize> = verts.into_iter().collect();
            let mut local = vec![u32::MAX; vertex_count];
            for (li, &gi) in verts.iter().enumerate() {
                local[gi] = li as u32;
            }
            let mapped = tris
                .into_iter()
                .map(|t| t.map(|i| local[i as usize]))
                .collect();
            (verts, mapped)
        })
        .collect()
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
/// 逐连通块独立骨热，再把权重按原顶点写回（对应原版 join 后 `data_transfer NEAREST`）。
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
    let mut mesh = VGroupMesh::new(vertices.to_vec());
    for (name, _, _) in &prepared.bones {
        mesh.new_group(name);
    }
    for (global_verts, part_tris) in loose_parts(vertices.len(), triangles) {
        let part_verts: Vec<Vec3> = global_verts.iter().map(|&i| vertices[i]).collect();
        let part_mesh = heat_weights(&part_verts, &part_tris, prepared)?;
        for (li, &gi) in global_verts.iter().enumerate() {
            for &(group, weight) in &part_mesh.memberships[li] {
                if weight != 0.0 {
                    mesh.set_weight(gi, group, weight, WeightMode::Replace);
                }
            }
        }
    }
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
