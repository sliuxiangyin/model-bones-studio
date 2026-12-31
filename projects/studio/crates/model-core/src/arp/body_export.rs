//! GLB 导出契约：ARP 变形骨 rest + 身体 PSEUDO_VOXELS 或挂件 HEAT_MAP 权重。
//!
//! 输入是全链路 `EditRig` 与 SHA 空间身体网格（`body_mesh.positions`），输出：
//! - `bones`：`DeformRig::from_edit` 的 ARP 变形骨（在 `prepare_heat_bind` 之前取，
//!   排除只供骨热使用的临时骨 `c_thigh_b` / `foot_heel_h`），rest 的 head/tail 按
//!   armature 对象缩放 `rig_scale` 转到世界空间（roll 不变，方向不变）。
//! - 逐顶点 top4 关节与归一化权重：HEAT_MAP 绑定 + `bind_improve_weights` 身体段后
//!   按权重降序（并列按骨序）取前 4 项并归一化；无权重顶点回退 `root.x`=1。
//! - `missing`：导出必需骨缺失列表（`export_checked` 用）。

use super::bind_heat::{BindHeatOptions, bind_mesh_heat, improve_bound_weights, prepare_heat_bind};
use super::deform_rig::DeformRig;
use super::edit_rig::EditRig;
use super::math::vec_roll_to_mat3;
use super::twist_weights::TwistInputs;
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use std::collections::HashMap;

/// GLB skin 名。
pub const SKIN_NAME: &str = "ARP Skeleton";
/// 每顶点最多写入的权重数（glTF `JOINTS_0`/`WEIGHTS_0` 单组）。
pub const MAX_INFLUENCES: usize = 4;

/// 导出必需骨：默认参数与夹具参数下都应存在的身体核心链。
const REQUIRED: [&str; 12] = [
    "root.x",
    "spine_01.x",
    "neck.x",
    "head.x",
    "shoulder.l",
    "shoulder.r",
    "hand.l",
    "hand.r",
    "foot.l",
    "foot.r",
    "toes_01.l",
    "toes_01.r",
];

/// 导出骨架的一根变形骨（rest 已是 SHA 世界空间，head/tail 已乘 `rig_scale`）。
#[derive(Clone, Debug)]
pub struct BodyBone {
    pub name: String,
    pub parent: Option<usize>,
    pub head: Vec3,
    pub tail: Vec3,
    pub roll: f32,
}

impl BodyBone {
    /// Blender EditBone 朝向矩阵（列为 X/Y/Z 轴）。
    pub fn matrix(&self) -> [[f32; 3]; 3] {
        vec_roll_to_mat3(self.tail - self.head, self.roll)
    }
}

/// GLB 身体蒙皮契约：ARP 骨 + 逐身体顶点 top4 关节/权重。
#[derive(Clone, Debug)]
pub struct BodyExport {
    pub bones: Vec<BodyBone>,
    /// 与 `body_mesh.positions` 一一对应；索引即 `bones` 下标。
    pub joints: Vec<[u16; MAX_INFLUENCES]>,
    /// 与 `joints` 平行，非零项和归一化为 1。
    pub weights: Vec<[f32; MAX_INFLUENCES]>,
    pub missing: Vec<String>,
}

impl BodyExport {
    pub fn missing_required(&self) -> Vec<String> {
        missing_required(self.bones.iter().map(|b| b.name.as_str()))
    }
}

/// 导出必需核心骨缺失列表（界面/预览与导出共用同一口径）。
pub fn missing_required<'a>(present: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let present: std::collections::HashSet<&str> = present.into_iter().collect();
    REQUIRED
        .iter()
        .filter(|name| !present.contains(**name))
        .map(|name| (*name).to_string())
        .collect()
}

/// 绑定选项：默认对齐 `bind_heat_fixture` 的 `heat_improve`（3.5 首期最小闭环，
/// Split Parts 等 `_bind_to_rig` 其余流程留待 3.1/3.3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyExportOptions {
    pub split_parts: bool,
    pub improve_weights: bool,
    pub improve_hips: bool,
    pub improve_heels: bool,
    pub smooth_twists: bool,
}

impl Default for BodyExportOptions {
    fn default() -> Self {
        Self {
            split_parts: true,
            improve_weights: true,
            improve_hips: true,
            improve_heels: true,
            smooth_twists: true,
        }
    }
}

/// 用全链路骨架与 SHA 空间身体网格生成 GLB 导出契约。
///
/// 注意 `prepare_heat_bind` 会修改 `rig`（启用 `c_thigh_b`、新建 `foot_heel_h`），
/// 因此变形骨清单必须在调用前从 `DeformRig::from_edit` 取出。
pub fn bind_body_export(
    rig: &mut EditRig,
    rig_scale: f32,
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    options: BodyExportOptions,
) -> Result<BodyExport> {
    let deform = DeformRig::from_edit(rig);
    ensure!(!deform.is_empty(), "ARP 变形骨为空，无法导出");
    let prepared = prepare_heat_bind(
        rig,
        rig_scale,
        BindHeatOptions {
            improve_hips: options.improve_hips,
            improve_heels: options.improve_heels,
        },
    );
    let mut mesh = bind_mesh_heat(vertices, triangles, &prepared, options.split_parts)?;
    if options.improve_weights {
        let twist_inputs = TwistInputs::from_rig(rig);
        improve_bound_weights(
            &mut mesh,
            &prepared.bones,
            &twist_inputs,
            &prepared,
            options.smooth_twists,
        )?;
    }
    ensure!(
        mesh.vertices.len() == vertices.len() && mesh.memberships.len() == vertices.len(),
        "蒙皮顶点数与身体网格不符"
    );
    pack_skin(&deform, rig_scale, &mesh).map(|(export, _)| export)
}

pub(super) fn bind_voxel_body(
    rig: &mut EditRig,
    rig_scale: f32,
    points: &[Vec3],
    triangles: &[[u32; 3]],
    object_offsets: &[usize],
    resolution: i32,
    regions: Option<&[crate::loader::BodyRegion]>,
) -> Result<(BodyExport, crate::loader::FullSkin)> {
    let deform = DeformRig::from_edit(rig);
    let twist = TwistInputs::from_rig(rig);
    let source = regions
        .filter(|labels| Some(&labels.len()) == object_offsets.first())
        .map(|labels| (labels, rig.clone()));
    let remesh = (super::bind_voxels::PseudoVoxelsType::Sharp, resolution);
    let mut result = bind_object_weights(rig, rig_scale, points, triangles, object_offsets, remesh, &twist)?;
    if let Some((labels, original)) = source {
        for left in [true, false] {
            if let Err(err) = refine_hand_weights(
                &mut result.skin,
                labels,
                triangles,
                &mut original.clone(),
                rig_scale,
                &twist,
                left,
            ) {
                eprintln!("ARP local hand left={left}, keeping original: {err:#}");
            }
        }
    }
    pack_bound_skin(&deform, rig_scale, result)
}

pub(super) fn bind_object_weights(
    rig: &mut EditRig,
    rig_scale: f32,
    points: &[Vec3],
    triangles: &[[u32; 3]],
    object_offsets: &[usize],
    (remesh_type, resolution): (super::bind_voxels::PseudoVoxelsType, i32),
    twist: &TwistInputs,
) -> Result<super::bind_voxels::BindVoxelsResult> {
    use super::bind_voxels::{BindVoxelsOptions, bind_voxels};
    use super::split_order::blender_mesh_edges;
    use super::weight_mesh::VGroupMesh;
    ensure!(
        !triangles.is_empty()
            && points.iter().all(|p| p.is_finite())
            && triangles
                .iter()
                .flatten()
                .all(|&i| (i as usize) < points.len()),
        "体素绑定输入坐标或三角面无效"
    );
    ensure!(object_offsets.last() == Some(&points.len())
        && object_offsets.windows(2).all(|pair| pair[0] < pair[1]), "无效的绑定对象范围");
    let faces: Vec<_> = triangles.iter().map(|t| t.to_vec()).collect();
    let mut result = bind_voxels(
        VGroupMesh::new(points.to_vec()),
        &faces,
        &blender_mesh_edges(triangles),
        rig,
        rig_scale,
        &BindVoxelsOptions {
            remesh_type,
            resolution,
            improve_twists: true,
            improve_hips: true,
            improve_heels: true,
        },
        twist,
    )?;
    // ARP cleans both selected meshes after the first transfer. Subsequent objects
    // therefore sample the cleaned proxy. No edges cross object boundaries.
    if object_offsets.len() > 1 {
        use super::mesh_ops::{fix_missing_weights, vertex_group_clean};
        use super::weight_transfer::{VertMapping, transfer_vgroup_weights};
        let body_len = object_offsets[0];
        let mut clothes = VGroupMesh::new(points[body_len..].to_vec());
        // Blender starts each destination object's nearest-hit history afresh.
        for pair in object_offsets.windows(2) {
            let mut object = VGroupMesh::new(points[pair[0]..pair[1]].to_vec());
            transfer_vgroup_weights(
                &result.voxelized,
                &result.voxelized_faces,
                &mut object,
                VertMapping::PolyInterpNearest,
            )?;
            ensure!(
                object.groups == result.skin.groups,
                "体素传递骨组顺序不一致"
            );
            #[cfg(test)]
            if let Some(path) = std::env::var_os("ARP_TRACE_TRANSFER_DIR") {
                let path = std::path::Path::new(&path).join(format!("preclean-{}.json", pair[0]));
                serde_json::to_writer(
                    std::io::BufWriter::new(std::fs::File::create_new(path)?),
                    &(&object.groups, &object.memberships),
                )?;
            }
            vertex_group_clean(&mut object, 0.01, false);
            clothes.memberships[pair[0] - body_len..pair[1] - body_len]
                .swap_with_slice(&mut object.memberships);
        }
        clothes.groups.clone_from(&result.skin.groups);
        let edges: Vec<_> = blender_mesh_edges(triangles)
            .into_iter()
            .filter(|e| e[0] as usize >= body_len)
            .map(|e| e.map(|i| i - body_len as u32))
            .collect();
        fix_missing_weights(&mut clothes, &edges);
        result.skin.memberships.truncate(body_len);
        result.skin.memberships.extend(clothes.memberships);
    }
    Ok(result)
}

fn pack_bound_skin(
    deform: &DeformRig,
    rig_scale: f32,
    result: super::bind_voxels::BindVoxelsResult,
) -> Result<(BodyExport, crate::loader::FullSkin)> {
    #[cfg(test)]
    if let Some(path) = std::env::var_os("ARP_VOXEL_DUMP") {
        let mesh = &result.skin;
        let rows: Vec<Vec<_>> = mesh
            .memberships
            .iter()
            .map(|r| r.iter().map(|&(i, w)| (&mesh.groups[i], w)).collect())
            .collect();
        let vox: Vec<_> = result
            .voxelized
            .vertices
            .iter()
            .map(|v| v.to_array())
            .collect();
        std::fs::write(path, serde_json::to_vec(&(rows, vox))?)?;
    }
    pack_skin(deform, rig_scale, &result.skin)
}

fn refine_hand_weights(
    skin: &mut super::weight_mesh::VGroupMesh,
    labels: &[crate::loader::BodyRegion],
    triangles: &[[u32; 3]],
    rig: &mut EditRig,
    rig_scale: f32,
    twist: &TwistInputs,
    left: bool,
) -> Result<()> {
    use crate::loader::BodyRegion::{Forearm, Hand};
    let points = &skin.vertices;
    let side = if left { ".l" } else { ".r" };
    let wrist = rig
        .bone(
            rig.index_of(&format!("hand{side}"))
                .context("missing wrist")?,
        )
        .head
        * rig_scale;
    let names: Vec<_> = (5..20)
        .filter_map(|i| super::arm_align::finger_deform_name(i, !left))
        .collect();
    ensure!(names.len() == 12, "missing finger mapping");
    let mut segments = Vec::new();
    for name in &names {
        let b = rig.bone(rig.index_of(name).context("missing finger bone")?);
        segments.push((b.head * rig_scale, b.tail * rig_scale));
    }
    let axis = segments[5].1 - wrist;
    ensure!(axis.length_squared() > 1e-12, "invalid hand length");
    let local_indices: Vec<_> = labels
        .iter()
        .enumerate()
        .filter_map(|(i, &l)| {
            (l == Hand(left)
                || (l == Forearm(left) && points[i].distance(wrist) < 0.48 * axis.length()))
            .then_some(i)
        })
        .collect();
    let groups = long_groups(&skin.groups, &names)?;
    let before = leakage(skin, &groups, &segments, &local_indices)?;
    eprintln!("ARP local left={left} before={before}");
    if before <= 0.05 {
        return Ok(());
    }
    let local = solve_hand(
        points,
        triangles,
        &local_indices,
        rig,
        rig_scale,
        twist,
        side,
    )?;
    let mapped = long_groups(&local.groups, &names)?;
    ensure!(
        local.memberships.len() == local_indices.len(),
        "local count"
    );
    let mut changes = Vec::new();
    for (row, &i) in local.memberships.iter().zip(&local_indices) {
        let u = (points[i] - wrist).dot(axis) / axis.length_squared();
        if labels[i] != Hand(left) || u <= 0.1 {
            continue;
        }
        if let Some(next) = blend_long(&skin.memberships[i], row, &groups, &mapped, u)? {
            changes.push((i, next));
        }
    }
    for (i, row) in &mut changes {
        std::mem::swap(row, &mut skin.memberships[*i]);
    }
    let after = leakage(skin, &groups, &segments, &local_indices).unwrap_or(f32::INFINITY);
    eprintln!(
        "ARP local left={left} after={after} changed={}",
        changes.len()
    );
    if after >= before {
        for (i, row) in changes {
            skin.memberships[i] = row;
        }
    }
    Ok(())
}

fn solve_hand(
    points: &[Vec3],
    triangles: &[[u32; 3]],
    local_indices: &[usize],
    rig: &mut EditRig,
    rig_scale: f32,
    twist: &TwistInputs,
    side: &str,
) -> Result<super::weight_mesh::VGroupMesh> {
    use super::bind_voxels::{BindVoxelsOptions, PseudoVoxelsType, bind_voxels};
    use super::split_order::blender_mesh_edges;
    use super::weight_mesh::VGroupMesh;
    for i in 0..rig.bones().len() {
        let b = rig.bone(i);
        if b.deform
            && !(b.name.ends_with(side)
                && ([
                    "hand", "forearm", "thumb", "pinky", "index", "middle", "ring",
                ]
                .iter()
                .any(|s| b.name.contains(s))))
        {
            rig.set_deform(i, false);
        }
    }
    let resolution = 7;
    ensure!(local_indices.len() >= 32, "insufficient hand vertices");
    let mut remap = vec![usize::MAX; points.len()];
    for (local, &global) in local_indices.iter().enumerate() {
        remap[global] = local;
    }
    let local_faces: Vec<[u32; 3]> = triangles
        .iter()
        .filter_map(|face| {
            let [a, b, c] = *face;
            let [a, b, c] = [remap[a as usize], remap[b as usize], remap[c as usize]];
            (a != usize::MAX && b != usize::MAX && c != usize::MAX)
                .then_some([a as u32, b as u32, c as u32])
        })
        .collect();
    ensure!(local_faces.len() >= 8, "insufficient hand faces");
    let local_points: Vec<_> = local_indices.iter().map(|&index| points[index]).collect();
    let local_edges = blender_mesh_edges(&local_faces);
    let local = bind_voxels(
        VGroupMesh::new(local_points),
        &local_faces
            .iter()
            .map(|face| face.to_vec())
            .collect::<Vec<_>>(),
        &local_edges,
        rig,
        rig_scale,
        &BindVoxelsOptions {
            remesh_type: PseudoVoxelsType::Sharp,
            resolution,
            improve_twists: true,
            improve_hips: true,
            improve_heels: true,
        },
        twist,
    )?;
    Ok(local.skin)
}

// Redistribute only existing long-finger mass. Preserve thumb, palm and wrist groups.
fn blend_long(
    base: &[(usize, f32)],
    row: &[(usize, f32)],
    groups: &[usize],
    mapped: &[usize],
    u: f32,
) -> Result<Option<Vec<(usize, f32)>>> {
    ensure!(
        row.iter().all(|p| p.1.is_finite() && p.1 >= 0.),
        "invalid local weights"
    );
    let mass: f32 = base
        .iter()
        .filter(|(g, _)| groups.contains(g))
        .map(|p| p.1)
        .sum();
    let total: f32 = row
        .iter()
        .filter(|(g, _)| mapped.contains(g))
        .map(|p| p.1)
        .sum();
    let t = ((u - 0.1) / 0.28).clamp(0., 1.) * ((mass.min(total) - 0.25) / 0.65).clamp(0., 1.);
    if t <= 0. {
        return Ok(None);
    }
    let alpha = t * t * (3. - 2. * t);
    let mut next = base.to_vec();
    for (g, w) in &mut next {
        if groups.contains(g) {
            *w *= 1. - alpha;
        }
    }
    for &(g, w) in row {
        if let Some(k) = mapped.iter().position(|&j| j == g) {
            let add = w * mass / total * alpha;
            if let Some(p) = next.iter_mut().find(|p| p.0 == groups[k]) {
                p.1 += add
            } else {
                next.push((groups[k], add))
            }
        }
    }
    ensure!(
        next.iter().all(|p| p.1.is_finite() && p.1 >= 0.),
        "invalid weights"
    );
    next.retain(|p| p.1 > 0.);
    Ok(Some(next))
}

#[test]
fn local_hand_preserves_mass_and_protected_groups() {
    let base = [(1, 0.91), (2, 0.09)];
    let mapped = long_groups(&["b".into(), "a".into()], &["a".into(), "b".into()]).unwrap();
    let merge = |u, row: &[(usize, f32)]| blend_long(&base, row, &[1, 3], &mapped, u);
    assert_eq!(
        merge(1., &[(0, 1.)]).unwrap().unwrap(),
        vec![(2, 0.09), (3, 0.91)]
    );
    assert!(merge(0.1, &[(0, 1.)]).unwrap().is_none());
    assert!(merge(1., &[]).unwrap().is_none());
    assert!(merge(1., &[(0, f32::NAN)]).is_err());
    let mid = merge(0.24, &[(0, 1.)]).unwrap().unwrap();
    assert!((mid.iter().map(|p| p.1).sum::<f32>() - 1.).abs() < 1e-6);
    assert!((mid[0].1 - 0.455).abs() < 1e-6);
}

fn long_groups(groups: &[String], names: &[String]) -> Result<Vec<usize>> {
    names
        .iter()
        .map(|n| {
            groups
                .iter()
                .position(|g| g == n)
                .context("missing long finger group")
        })
        .collect()
}

// Maximum per-digit P95 of other long fingers' influence near a distal segment.
fn leakage(
    skin: &super::weight_mesh::VGroupMesh,
    groups: &[usize],
    segments: &[(Vec3, Vec3)],
    ids: &[usize],
) -> Result<f32> {
    let mut worst = 0f32;
    for digit in 0..4 {
        let (a, b) = segments[digit * 3 + 2];
        let d = b - a;
        ensure!(d.length_squared() > 1e-12, "degenerate digit");
        let mut samples = Vec::new();
        for &i in ids {
            let p = skin.vertices[i] - a;
            let u = p.dot(d) / d.length_squared();
            if !(0.35..=1.25).contains(&u) || (p - u * d).length() > 0.55 * d.length() {
                continue;
            }
            let mut other = 0.;
            for &(g, w) in &skin.memberships[i] {
                if let Some(k) = groups.iter().position(|&j| j == g)
                    && k / 3 != digit
                {
                    other += w;
                }
            }
            samples.push(other);
        }
        ensure!(samples.len() >= 3, "too few tip samples for digit {digit}");
        samples.sort_unstable_by(f32::total_cmp);
        worst = worst.max(samples[(samples.len() - 1) * 95 / 100]);
    }
    Ok(worst)
}

fn pack_skin(
    deform: &DeformRig,
    rig_scale: f32,
    mesh: &super::weight_mesh::VGroupMesh,
) -> Result<(BodyExport, crate::loader::FullSkin)> {
    let bones: Vec<BodyBone> = deform
        .bones()
        .iter()
        .map(|b| BodyBone {
            name: b.name.clone(),
            parent: b.parent,
            head: b.head * rig_scale,
            tail: b.tail * rig_scale,
            roll: b.roll,
        })
        .collect();
    let mut group_bone: Vec<usize> = Vec::with_capacity(mesh.groups.len());
    for (i, group) in mesh.groups.iter().enumerate() {
        let bone = deform
            .index_of(group)
            .with_context(|| format!("蒙皮组 {group} 不在变形骨中"))?;
        debug_assert_eq!(bones[bone].name, mesh.groups[i]);
        group_bone.push(bone);
    }
    let root = deform
        .index_of("root.x")
        .or_else(|| bones.iter().position(|b| b.parent.is_none()))
        .context("ARP 变形骨缺少根骨")?;
    let (joints, weights) = top4_rows(&mesh.memberships, &group_bone, root)?;
    let mut export = BodyExport {
        bones,
        joints,
        weights,
        missing: Vec::new(),
    };
    export.missing = export.missing_required();
    let mut full = crate::loader::FullSkin::new();
    for (index, row) in mesh
        .memberships
        .iter()
        .enumerate()
        .filter(|(_, r)| r.len() >= 3)
    {
        let mut items: Vec<_> = row
            .iter()
            .filter(|(_, w)| w.is_finite() && *w > 0.0)
            .map(|&(group, w)| (group_bone[group], w))
            .collect();
        // DQ hemisphere selection depends on the accumulated rotation. Preserve
        // source order for 3/4 influences when the editable top four reordered them.
        let reordered = items.len() >= 3 && items.iter().zip(export.joints[index])
            .any(|(&(joint, _), slot)| joint != slot as usize);
        if items.len() > MAX_INFLUENCES || reordered {
            let sum: f32 = items.iter().map(|(_, w)| w).sum();
            ensure!(sum.is_finite(), "invalid full skin sum at {index}");
            for (_, w) in &mut items {
                *w /= sum;
            }
            full.insert(index, items);
        }
    }
    Ok((export, full))
}

#[test]
fn dq_preview_keeps_membership_order_without_reordering_export_slots() -> Result<()> {
    let rig = DeformRig::from_edit(&EditRig::from_template());
    let mut mesh = super::weight_mesh::VGroupMesh::new(vec![Vec3::ZERO; 4]);
    for bone in &rig.bones()[..5] {
        mesh.new_group(&bone.name);
    }
    mesh.memberships = vec![
        vec![(0, 0.45), (1, 0.03), (2, 0.47)],
        vec![(1, 0.1), (2, 0.4), (3, 0.3), (4, 0.2)],
        vec![(0, 0.6), (1, 0.3), (2, 0.1)],
        vec![(1, 0.1), (0, 0.9)],
    ];
    let (export, full) = pack_skin(&rig, 1.0, &mesh)?;
    assert_eq!(&export.joints[0][..3], &[2, 0, 1]);
    assert_eq!(export.joints[1], [2, 3, 4, 1]);
    assert_eq!(full.len(), 2);
    for i in 0..2 {
        let row = &full[&i];
        assert!(row.iter().map(|v| v.0).eq(mesh.memberships[i].iter().map(|v| v.0)));
        assert!((row.iter().map(|v| v.1).sum::<f32>() - 1.).abs() < 1e-6);
    }
    Ok(())
}

/// 每顶点取权重最高的 4 个骨骼并归一化；无有效权重回退根骨。
pub(super) fn top4_rows(
    memberships: &[Vec<(usize, f32)>],
    group_bone: &[usize],
    root: usize,
) -> Result<(Vec<[u16; MAX_INFLUENCES]>, Vec<[f32; MAX_INFLUENCES]>)> {
    let mut joints = Vec::with_capacity(memberships.len());
    let mut weights = Vec::with_capacity(memberships.len());
    for (vert, row) in memberships.iter().enumerate() {
        let mut items: Vec<(usize, f32)> = row
            .iter()
            .filter(|&&(_, weight)| weight > 0.0 && weight.is_finite())
            .map(|&(group, weight)| (group_bone[group], weight))
            .collect();
        items.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        items.truncate(MAX_INFLUENCES);
        let sum: f32 = items.iter().map(|item| item.1).sum();
        let mut joint_row = [u16::try_from(root)?; MAX_INFLUENCES];
        let mut weight_row = [0.0f32; MAX_INFLUENCES];
        if sum > 0.0 {
            for (slot, &(bone, weight)) in items.iter().enumerate() {
                joint_row[slot] = u16::try_from(bone).context("关节下标超出 u16")?;
                weight_row[slot] = weight / sum;
            }
        } else {
            weight_row[0] = 1.0;
        }
        ensure!(
            weight_row.iter().all(|w| w.is_finite()),
            "顶点 {vert} 权重无效"
        );
        joints.push(joint_row);
        weights.push(weight_row);
    }
    Ok((joints, weights))
}

/// 便利：按骨名查下标（导出/测试定位用）。
pub fn bone_index(export: &BodyExport, name: &str) -> Option<usize> {
    let map: HashMap<&str, usize> = export
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    map.get(name).copied()
}
