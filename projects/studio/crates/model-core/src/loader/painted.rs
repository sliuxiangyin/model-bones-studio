//! 模型旁的手绘增量。只记录被编辑的主体顶点，槽位使用完整骨架的下标。
use super::{BodyMesh, DraftSkeleton, SkinWeights, Vertex};
use crate::skinning::{Influence, Slots};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Serialize, Deserialize)]
struct Layer {
    version: u32,
    topology: String,
    bones: Vec<String>,
    vertices: BTreeMap<usize, Slots>,
}

fn topology(mesh: &BodyMesh) -> String {
    let mut hash = crate::hand_bones::vertex_signature(&mesh.positions);
    for &index in mesh.triangles.iter().flatten() {
        hash = (hash ^ index as u64).wrapping_mul(0x100000001b3);
    }
    format!("{}-{hash:016x}", mesh.positions.len())
}

fn validate(index: usize, slots: &Slots, mesh: &BodyMesh, rig: &DraftSkeleton) -> Result<()> {
    ensure!(index < mesh.positions.len(), "顶点 {index} 越界");
    let (joints, weights) = slots;
    ensure!(
        (weights.iter().sum::<f32>() - 1.).abs() <= 1e-4,
        "顶点 {index} 权重未归一化"
    );
    for (i, (&joint, &w)) in joints.iter().zip(weights).enumerate() {
        let bone = rig.bones.get(joint as usize).context("骨骼索引越界")?;
        ensure!(
            w.is_finite() && (0.0..=1.).contains(&w),
            "顶点 {index} 权重无效"
        );
        if w > 0. {
            ensure!(bone.deform, "顶点 {index} 指向控制骨");
            ensure!(
                !(0..i).any(|k| weights[k] > 0. && joints[k] == joint),
                "顶点 {index} 骨骼重复"
            );
        }
    }
    Ok(())
}

fn read(path: &Path, mesh: &BodyMesh, rig: &DraftSkeleton) -> Result<Layer> {
    let signature = topology(mesh);
    let bones: Vec<_> = rig.bones.iter().map(|b| b.name.clone()).collect();
    if !path.try_exists()? {
        return Ok(Layer {
            version: 1,
            topology: signature,
            bones,
            vertices: BTreeMap::new(),
        });
    }
    let layer: Layer = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(layer.version == 1, "不支持的手绘权重版本 {}", layer.version);
    ensure!(
        layer.topology == signature,
        "手绘层拓扑 {} 与当前主体 {} 不同，已保留原文件",
        layer.topology,
        signature
    );
    Ok(layer)
}

fn check_bones(layer: &Layer, mesh: &BodyMesh, rig: &DraftSkeleton) -> Result<()> {
    ensure!(
        layer
            .bones
            .iter()
            .map(String::as_str)
            .eq(rig.bones.iter().map(|b| b.name.as_str())),
        "手绘层骨架不匹配，原 {} 骨，当前 {} 骨，已保留原文件",
        layer.bones.len(),
        rig.bones.len()
    );
    for (&index, slots) in &layer.vertices {
        validate(index, slots, mesh, rig)?;
    }
    Ok(())
}

pub(crate) fn apply(
    input: &Path,
    mesh: &BodyMesh,
    rig: &DraftSkeleton,
    ranges: &[(u32, usize, usize)],
    vertices: &mut [Vertex],
    weights: &mut Arc<SkinWeights>,
    mut arp_rows: Option<&mut super::FullSkin>,
) -> Result<()> {
    let path = crate::project::data_path(
        input,
        crate::project::Group::Skin,
        crate::project::files::PAINTED_WEIGHTS,
    )?;
    if !path.try_exists()? {
        return Ok(());
    }
    let layer =
        read(&path, mesh, rig).with_context(|| format!("读取手绘权重 {} 失败", path.display()))?;
    // v1 保存完整骨序。ARP 运行时根骨固定在第零槽，基础骨架先加载。
    let arp_layer = layer.bones.first().is_some_and(|name| name == "root.x");
    if arp_layer != arp_rows.is_some() {
        return Ok(());
    }
    check_bones(&layer, mesh, rig)
        .with_context(|| format!("读取手绘权重 {} 失败", path.display()))?;
    let weights = Arc::get_mut(weights).context("手绘层应在发布蒙皮前应用")?;
    let palette: Vec<_> = rig
        .bones
        .iter()
        .map(|b| weights.palette.iter().position(|n| n == &b.name))
        .collect();
    for (index, (joints, values)) in layer.vertices {
        let &(gpu, _, base) = ranges
            .iter()
            .find(|&&(_, len, start)| index >= start && index - start < len)
            .context("主体顶点映射缺失")?;
        let vertex = &mut vertices[gpu as usize + (index - base)];
        if let Some(rows) = arp_rows.as_deref_mut() {
            // 四槽手绘值覆盖此主体顶点的自动多权重，挂件键在主体范围之外。
            rows.remove(&index);
        }
        vertex.joints = joints;
        vertex.weights = values;
        let row = &mut weights.per_vertex[index];
        for i in 0..4 {
            let bone = if values[i] > 0. {
                palette[joints[i] as usize].context("骨骼不在蒙皮调色板内")?
            } else {
                0
            };
            row[i] = Influence {
                bone: bone as u16,
                weight: values[i],
            };
        }
        row.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    }
    Ok(())
}

pub fn save(
    input: &Path,
    mesh: &BodyMesh,
    rig: &DraftSkeleton,
    edits: &BTreeMap<usize, Slots>,
) -> Result<PathBuf> {
    let path = crate::project::data_path(
        input,
        crate::project::Group::Skin,
        crate::project::files::PAINTED_WEIGHTS,
    )?;
    let mut layer =
        read(&path, mesh, rig).with_context(|| format!("校验 {} 失败", path.display()))?;
    check_bones(&layer, mesh, rig)?;
    for (&index, &slots) in edits {
        validate(index, &slots, mesh, rig)?;
        layer.vertices.insert(index, slots);
    }
    let bytes = serde_json::to_vec(&layer)?;
    crate::project::write_atomic(&path, &bytes)?;
    Ok(path)
}

pub fn export_copy(input: &Path) -> Result<PathBuf> {
    let project = crate::project::paths_for(input)?;
    let dir = project.ensure_group(crate::project::Group::Exports)?;
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "model".into());
    for i in 0..10000 {
        let name = if i == 0 {
            format!("{stem}.weighted.glb")
        } else {
            format!("{stem}.weighted-{i}.glb")
        };
        let output = dir.join(name);
        if !output.try_exists()? {
            crate::export::export_glb(input, &output)?;
            return Ok(output);
        }
    }
    anyhow::bail!("未找到可用的导出文件名")
}
