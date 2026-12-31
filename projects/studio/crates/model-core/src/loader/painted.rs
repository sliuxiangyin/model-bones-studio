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

// v1 的索引只在文件自己的骨表内有效。先完整校验，再覆盖任何自动权重。
fn remap(layer: &mut Layer, current: Vec<String>) -> Result<bool> {
    fn indices(names: &[String]) -> Result<BTreeMap<&str, u32>> {
        let mut map = BTreeMap::new();
        for (i, name) in names.iter().enumerate() {
            ensure!(
                !name.is_empty() && map.insert(name.as_str(), i as u32).is_none(),
                "骨名为空或重复：{name}"
            );
        }
        Ok(map)
    }
    indices(&layer.bones)?;
    let target = indices(&current)?;
    if layer.bones == current {
        return Ok(false);
    }
    ensure!(
        layer.bones.iter().any(|n| n == "root.x") == target.contains_key("root.x"),
        "手绘层与当前骨架类型不同"
    );
    let mut rows = layer.vertices.clone();
    for (&index, (joints, weights)) in &mut rows {
        for (joint, &weight) in joints.iter_mut().zip(weights.iter()) {
            if weight == 0. {
                *joint = 0;
                continue;
            }
            let name = layer
                .bones
                .get(*joint as usize)
                .context("手绘骨骼索引越界")?;
            *joint = *target
                .get(name.as_str())
                .with_context(|| format!("顶点 {index} 使用的骨骼 {name} 已缺失"))?;
        }
    }
    layer.vertices = rows;
    layer.bones = current;
    Ok(true)
}

fn check_bones(layer: &mut Layer, mesh: &BodyMesh, rig: &DraftSkeleton) -> Result<bool> {
    let changed = remap(layer, rig.bones.iter().map(|b| b.name.clone()).collect())?;
    for (&index, slots) in &layer.vertices {
        validate(index, slots, mesh, rig)?;
    }
    Ok(changed)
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
    let prepared = (|| -> Result<_> {
        let mut layer = read(&path, mesh, rig)?;
        if layer.bones.iter().any(|name| name == "root.x") != arp_rows.is_some() {
            return Ok(None);
        }
        let changed = check_bones(&mut layer, mesh, rig)?;
        for (joints, values) in layer.vertices.values() {
            for (&joint, &value) in joints.iter().zip(values) {
                ensure!(
                    value == 0. || weights.palette.contains(&layer.bones[joint as usize]),
                    "骨骼不在蒙皮调色板内"
                );
            }
        }
        Ok(Some((layer, changed)))
    })();
    let layer = match prepared {
        Ok(None) => return Ok(()),
        Ok(Some((layer, changed))) => {
            if changed {
                crate::arp::binding_store::report(
                    input,
                    format!(
                        "已按骨名恢复 {} 个手绘顶点，原文件未改动",
                        layer.vertices.len()
                    ),
                );
            }
            layer
        }
        Err(error) => {
            let warning = format!(
                "手绘权重加载失败，已保留原文件并使用自动权重：{error:#}（{}）",
                path.display()
            );
            eprintln!("{warning}");
            crate::arp::binding_store::report(input, warning);
            return Ok(());
        }
    };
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
    let migrated = check_bones(&mut layer, mesh, rig)?;
    for (&index, &slots) in edits {
        validate(index, &slots, mesh, rig)?;
        layer.vertices.insert(index, slots);
    }
    let bytes = serde_json::to_vec(&layer)?;
    if migrated {
        let dir = crate::project::paths_for(input)?.ensure_group(crate::project::Group::Backups)?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let backup = dir.join(format!("painted-weights-{stamp}.json"));
        crate::project::write_atomic(&backup, &fs::read(&path)?)
            .context("迁移前备份手绘权重失败")?;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migration_backs_up_and_missing_joint_protects_file() -> Result<()> {
        use crate::skeleton::{RigStatus, SkeletonBone};
        let dir = crate::project::workdir()?.join("painted-migration-test");
        fs::create_dir_all(&dir)?;
        let input = dir.join(format!(
            "case-{}.glb",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::write(&input, b"fixture")?;
        let mesh = BodyMesh {
            positions: vec![glam::Vec3::ZERO],
            triangles: vec![],
        };
        let mut rig = DraftSkeleton {
            status: RigStatus::Draft,
            character_height: 1.,
            bones: layer()
                .bones
                .into_iter()
                .map(|name| SkeletonBone {
                    name,
                    parent: None,
                    head: glam::Vec3::ZERO,
                    tail: glam::Vec3::Z,
                    deform: true,
                    axes: glam::Mat3::IDENTITY,
                })
                .collect(),
        };
        let path = save(&input, &mesh, &rig, &layer().vertices)?;
        let old = fs::read(&path)?;
        rig.bones.swap(1, 2);
        save(&input, &mesh, &rig, &BTreeMap::new())?;
        let backup = crate::project::paths_for(&input)?.group(crate::project::Group::Backups);
        assert_eq!(
            fs::read(fs::read_dir(backup)?.next().unwrap()?.path())?,
            old
        );
        let migrated = fs::read(&path)?;
        assert_eq!(
            serde_json::from_slice::<Layer>(&migrated)?.vertices[&0].0,
            [2, 1, 0, 0]
        );
        rig.bones.remove(1);
        let mut rows = super::super::FullSkin::new();
        let mut weights = Arc::new(SkinWeights {
            solver: String::new(),
            palette: vec![],
            per_vertex: vec![],
            jaw_region: None,
        });
        let shared = weights.clone();
        apply(
            &input,
            &mesh,
            &rig,
            &[],
            &mut [],
            &mut weights,
            Some(&mut rows),
        )?;
        assert!(Arc::ptr_eq(&shared, &weights));
        assert!(save(&input, &mesh, &rig, &BTreeMap::new()).is_err());
        assert_eq!(fs::read(&path)?, migrated);
        Ok(())
    }
    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }
    fn layer() -> Layer {
        Layer {
            version: 1,
            topology: String::new(),
            bones: names(&["root.x", "head.x", "neck.x", "unused"]),
            vertices: BTreeMap::from([(0, ([1, 2, 3, 0], [0.7, 0.3, 0., 0.]))]),
        }
    }
    #[test]
    fn reorder_and_unused_changes_preserve_influences() -> Result<()> {
        let mut l = layer();
        let new = names(&["root.x", "neck.x", "head.x"]);
        assert!(remap(&mut l, new.clone())?);
        assert_eq!(l.vertices[&0], ([2, 1, 0, 0], [0.7, 0.3, 0., 0.]));
        assert!(!remap(&mut l, new)?);
        assert!(remap(
            &mut l,
            names(&["root.x", "new", "head.x", "neck.x"])
        )?);
        assert_eq!(l.vertices[&0], ([2, 3, 0, 0], [0.7, 0.3, 0., 0.]));
        Ok(())
    }
    #[test]
    fn missing_duplicate_and_foreign_bones_fail_closed() {
        let mut l = layer();
        for new in [
            names(&["root.x", "head.x"]),
            names(&["root.x", "head.x", "neck.x", "neck.x"]),
            names(&["root", "head.x", "neck.x"]),
        ] {
            assert!(remap(&mut l, new).is_err());
            assert_eq!(l.vertices, layer().vertices);
        }
        l.bones[3] = "neck.x".into();
        assert!(remap(&mut l, layer().bones).is_err());
    }
}
