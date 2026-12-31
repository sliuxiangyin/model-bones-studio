//! Read SHA body influences without solving, clipping or applying local rules.
use std::collections::HashSet;

use anyhow::{Context, Result, ensure};
use glam::Mat4;
use gltf::{
    Semantic,
    accessor::{DataType, Dimensions},
};

use super::{BodyMesh, DraftSkeleton, MeshPart, SkinWeights};
use crate::skinning::Influence;

mod rig;

pub(super) fn source_rig(file: &gltf::Gltf, draft: &DraftSkeleton) -> Result<DraftSkeleton> {
    rig::reconstruct(file, draft)
}

#[cfg(test)]
mod tests;

pub(super) fn read(
    file: &gltf::Gltf,
    mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
    parts: &[MeshPart],
) -> Result<SkinWeights> {
    let palette: Vec<_> = skeleton
        .bones
        .iter()
        .filter(|b| b.deform)
        .map(|b| b.name.clone())
        .collect();
    ensure!(!palette.is_empty(), "SHA 缺少变形骨");
    let mut per_vertex = Vec::with_capacity(mesh.positions.len());
    visit(file, skeleton, parts, &palette, true, |part, rows| {
        ensure!(part.vertex_count == rows.len(), "原始主体图元顶点数不一致");
        per_vertex.extend(rows);
        Ok(())
    })?;
    ensure!(
        !per_vertex.is_empty() && per_vertex.len() == mesh.positions.len(),
        "原始绑定与主体顶点数不一致"
    );
    Ok(SkinWeights {
        solver: "original".into(),
        palette,
        per_vertex,
        jaw_region: None,
    })
}

// Unlike the body palette, attachments can legitimately reference root and eye controls.
pub(super) fn restore_parts(
    file: &gltf::Gltf,
    skeleton: &DraftSkeleton,
    parts: &[MeshPart],
    vertices: &mut [super::Vertex],
) -> Result<()> {
    let palette: Vec<_> = skeleton.bones.iter().map(|b| b.name.clone()).collect();
    // Auto mode can still fall back to the solver on any validation error.
    let mut pending = Vec::new();
    visit(file, skeleton, parts, &palette, false, |part, rows| {
        ensure!(
            part.vertex_count == rows.len()
                && vertices
                    .get(part.vertex_start..)
                    .is_some_and(|v| v.len() >= rows.len()),
            "附属网格顶点范围错误"
        );
        pending.push((part.vertex_start, rows));
        Ok(())
    })?;
    for (start, rows) in pending {
        for (v, row) in vertices[start..].iter_mut().zip(rows) {
            v.joints = row.map(|i| i.bone as u32);
            v.weights = row.map(|i| i.weight);
        }
    }
    Ok(())
}

// apply_body_selection concatenates confirmed parts in loader traversal order.
fn visit(
    file: &gltf::Gltf,
    skeleton: &DraftSkeleton,
    parts: &[MeshPart],
    palette: &[String],
    body: bool,
    mut apply: impl FnMut(&MeshPart, Vec<[Influence; 4]>) -> Result<()>,
) -> Result<()> {
    let blob = file.blob.as_deref().context("原始绑定缺少 GLB 内嵌数据")?;
    ensure!(
        file.buffers().count() == 1
            && file.buffers().all(
                |b| matches!(b.source(), gltf::buffer::Source::Bin) && b.length() <= blob.len()
            ),
        "原始绑定要求单个完整的内嵌缓冲区"
    );
    let nodes: Vec<_> = file.nodes().collect();
    let transforms = transforms(file)?;
    ensure!(palette.len() <= u16::MAX as usize + 1, "SHA 骨骼数量超限");
    let mut names = HashSet::new();
    ensure!(
        skeleton.bones.iter().all(|b| names.insert(&b.name)),
        "SHA 骨名重复"
    );
    for part in parts.iter().filter(|p| p.is_body == body) {
        let node = nodes.get(part.source_node).context("原始网格节点越界")?;
        let skin = node
            .skin()
            .with_context(|| format!("网格 {} 缺少原始 skin", part.node))?;
        let mapping = joint_map(&skin, blob, &transforms, node.index(), skeleton, palette)?;
        let primitive = node
            .mesh()
            .and_then(|m| m.primitives().nth(part.primitive))
            .context("缺少原始图元")?;
        let mut rows = Vec::with_capacity(part.vertex_count);
        append_weights(&primitive, blob, &mapping, part.vertex_count, &mut rows).map_err(|e| {
            anyhow::anyhow!("网格 {}#{} 原始绑定无效：{e:#}", part.node, part.primitive)
        })?;
        apply(part, rows)?;
    }
    Ok(())
}

type Transform = Option<(Option<usize>, Mat4)>;

fn transforms(file: &gltf::Gltf) -> Result<Vec<Transform>> {
    let scene = file
        .default_scene()
        .or_else(|| file.scenes().next())
        .context("原始绑定缺少场景")?;
    let mut transforms = vec![None; file.nodes().count()];
    let mut stack: Vec<_> = scene.nodes().map(|n| (n, None, Mat4::IDENTITY)).collect();
    while let Some((node, parent, world)) = stack.pop() {
        let world = world * Mat4::from_cols_array_2d(&node.transform().matrix());
        ensure!(
            transforms[node.index()].replace((parent, world)).is_none(),
            "原始绑定节点 {} 存在多个父级或环",
            node.index()
        );
        stack.extend(node.children().map(|n| (n, Some(node.index()), world)));
    }
    Ok(transforms)
}

fn joint_map(
    skin: &gltf::Skin<'_>,
    blob: &[u8],
    transforms: &[Transform],
    mesh_node: usize,
    skeleton: &DraftSkeleton,
    palette: &[String],
) -> Result<Vec<Option<u16>>> {
    let (_, mesh_world) = transforms[mesh_node].context("主体不在当前场景中")?;
    let joints: Vec<_> = skin.joints().collect();
    let mut names = HashSet::new();
    for joint in &joints {
        let name = joint.name().context("原始绑定关节缺少骨名")?;
        ensure!(names.insert(name), "原始绑定骨名重复：{name}");
    }
    let accessor = skin
        .inverse_bind_matrices()
        .context("原始绑定缺少 inverseBindMatrices 逆绑定矩阵")?;
    check_accessor(&accessor, Dimensions::Mat4, joints.len())?;
    let inverse = skin
        .reader(|_| Some(blob))
        .read_inverse_bind_matrices()
        .context("无法读取逆绑定矩阵")?;
    let basis = Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let mut mapping = Vec::new();
    for (joint, matrix) in joints.iter().zip(inverse) {
        let name = joint.name().context("缺少关节名")?;
        let bone = skeleton
            .bone(name)
            .with_context(|| format!("原始骨骼 {name} 不在当前 SHA 骨架中"))?;
        let (parent, world) =
            transforms[joint.index()].with_context(|| format!("原始骨骼 {name} 不在场景中"))?;
        let expected_parent = match &bone.parent {
            Some(p) => Some(
                joints
                    .iter()
                    .find(|j| j.name() == Some(p))
                    .with_context(|| format!("原始骨骼 {name} 缺少父骨 {p}"))?
                    .index(),
            ),
            None => None,
        };
        ensure!(
            parent == expected_parent,
            "原始骨骼 {name} 父级与 SHA 不兼容"
        );
        let expected = basis * Mat4::from_translation(bone.head) * Mat4::from_mat3(bone.axes);
        ensure!(
            world.is_finite() && world.abs_diff_eq(expected, 1e-4),
            "原始骨骼 {name} 静止位置或轴向与 SHA 不兼容"
        );
        let inverse = Mat4::from_cols_array_2d(&matrix);
        ensure!(
            inverse.is_finite()
                && inverse.determinant() != 0.0
                && (world * inverse).abs_diff_eq(mesh_world, 1e-4),
            "原始骨骼 {name} 逆绑定矩阵与网格不兼容"
        );
        mapping.push(palette.iter().position(|n| n == name).map(|i| i as u16));
    }
    ensure!(mapping.len() == joints.len(), "逆绑定矩阵数量错误");
    Ok(mapping)
}

fn check_accessor(a: &gltf::Accessor<'_>, dims: Dimensions, count: usize) -> Result<()> {
    ensure!(
        count > 0 && a.count() == count && a.dimensions() == dims && a.sparse().is_none(),
        "绑定属性 {} 数量、维度错误或使用稀疏存储",
        a.index()
    );
    if dims == Dimensions::Mat4 {
        ensure!(
            a.data_type() == DataType::F32 && !a.normalized(),
            "逆绑定矩阵必须为浮点数"
        );
    }
    let view = a.view().context("绑定属性缺少缓冲视图")?;
    let stride = view.stride().unwrap_or(a.size());
    ensure!(
        stride >= a.size()
            && view
                .offset()
                .checked_add(view.length())
                .is_some_and(|end| end <= view.buffer().length())
            && (count - 1)
                .checked_mul(stride)
                .and_then(|len| len.checked_add(a.offset()))
                .and_then(|len| len.checked_add(a.size()))
                .is_some_and(|end| end <= view.length()),
        "绑定属性 {} 缓冲区越界",
        a.index()
    );
    Ok(())
}

/// Recover only a complete, explicit rigid source binding. The ARP Mixamo
/// preset maps mixamorig:Head to c_head.x. GLB exporters may omit the colon.
pub(crate) fn rigid_head_sources(file: &gltf::Gltf, parts: &[MeshPart]) -> Vec<usize> {
    let Some(blob) = file.blob.as_deref() else { return Vec::new() };
    if file.buffers().count() != 1 || !file.buffers().all(|b| {
        matches!(b.source(), gltf::buffer::Source::Bin) && b.length() <= blob.len()
    }) {
        return Vec::new();
    }
    let nodes: Vec<_> = file.nodes().collect();
    parts.iter().filter(|p| !p.is_body && p.vertex_count > 0).filter_map(|part| {
        let node = nodes.get(part.source_node)?;
        let skin = node.skin()?;
        let mapping: Vec<_> = skin.joints().map(|joint| {
            matches!(joint.name(), Some("mixamorig:Head" | "mixamorigHead")).then_some(0)
        }).collect();
        if mapping.iter().flatten().count() != 1 { return None; }
        let primitive = node.mesh()?.primitives().nth(part.primitive)?;
        let mut rows = Vec::with_capacity(part.vertex_count);
        append_weights(&primitive, blob, &mapping, part.vertex_count, &mut rows).ok()?;
        (rows.len() == part.vertex_count && rows.iter().all(|row| row[0].weight == 1.0))
            .then_some(part.vertex_start)
    }).collect()
}

fn append_weights(
    primitive: &gltf::Primitive<'_>,
    blob: &[u8],
    mapping: &[Option<u16>],
    count: usize,
    out: &mut Vec<[Influence; 4]>,
) -> Result<()> {
    for (semantic, _) in primitive.attributes() {
        if let Semantic::Joints(set) | Semantic::Weights(set) = semantic {
            ensure!(set == 0, "无法无损保留第 {} 组关节或权重", set + 1);
        }
    }
    let j = primitive
        .get(&Semantic::Joints(0))
        .context("缺少 JOINTS_0")?;
    let w = primitive
        .get(&Semantic::Weights(0))
        .context("缺少 WEIGHTS_0")?;
    check_accessor(&j, Dimensions::Vec4, count)?;
    check_accessor(&w, Dimensions::Vec4, count)?;
    ensure!(
        matches!(j.data_type(), DataType::U8 | DataType::U16) && !j.normalized(),
        "JOINTS_0 类型无效"
    );
    ensure!(
        matches!(
            (w.data_type(), w.normalized()),
            (DataType::F32, false) | (DataType::U8 | DataType::U16, true)
        ),
        "WEIGHTS_0 类型或归一化标志无效"
    );
    let reader = primitive.reader(|_| Some(blob));
    let joints = reader
        .read_joints(0)
        .context("无法读取 JOINTS_0")?
        .into_u16();
    let weights = reader
        .read_weights(0)
        .context("无法读取 WEIGHTS_0")?
        .into_f32();
    for (index, (ids, values)) in joints.zip(weights).enumerate() {
        let mut row = [Influence {
            bone: 0,
            weight: 0.0,
        }; 4];
        let mut sum = 0.0;
        for (slot, (id, weight)) in ids.into_iter().zip(values).enumerate() {
            let bone = mapping
                .get(id as usize)
                .with_context(|| format!("顶点 {index} 关节 {id} 越界"))?;
            ensure!((0.0..=1.0).contains(&weight), "顶点 {index} 权重无效");
            if weight > 0.0 {
                let bone = bone.with_context(|| format!("顶点 {index} 使用非变形关节 {id}"))?;
                ensure!(
                    !row[..slot].iter().any(|i| i.weight > 0.0 && i.bone == bone),
                    "顶点 {index} 关节重复"
                );
                row[slot] = Influence { bone, weight };
                sum += weight;
            }
        }
        ensure!(
            (sum - 1.0_f32).abs() <= 1e-5,
            "顶点 {index} 权重和 {sum} 无效"
        );
        row.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        out.push(row);
    }
    Ok(())
}
