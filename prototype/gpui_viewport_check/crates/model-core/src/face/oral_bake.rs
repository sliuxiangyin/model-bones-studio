//! Bind an independent Studio mouth primitive in its original vertex order.
use super::WeightRow;
use crate::face::{constraint_pose::BoneInput, jaw_heat};
use crate::loader::{MouthKind, MouthPart};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use std::collections::BTreeMap;

pub type BindSegments = BTreeMap<String, [[f32; 3]; 2]>;

const TONGUE: [&str; 3] = ["DEF-tongue", "DEF-tongue.001", "DEF-tongue.002"];

/// Same palette as the head. Reuse the compiled pose table for every primitive.
pub fn bind_oral(
    part: &MouthPart,
    bones: &[BoneInput],
    palette: &[String],
    rest_segments: &BindSegments,
    modifier: Option<&jaw_heat::BindModifier>,
) -> Result<Vec<Vec<WeightRow>>> {
    ensure!(
        part.vertex_count > 0
            && part.vertex_count == part.positions.len()
            && part.positions.iter().all(|p| p.is_finite()),
        "口腔部件顶点无效"
    );
    let index = |name: &str| -> Result<usize> {
        let mut ids = palette
            .iter()
            .enumerate()
            .filter(|(_, n)| n.as_str() == name);
        let (id, _) = ids.next().with_context(|| format!("调色板缺少 {name}"))?;
        ensure!(ids.next().is_none(), "调色板重复 {name}");
        Ok(id)
    };
    let tooth = match part.kind {
        MouthKind::TeethUpper => Some("DEF-teeth.T"),
        MouthKind::TeethLower => Some("DEF-teeth.B"),
        MouthKind::Tongue => None,
    };
    if let Some(name) = tooth {
        ensure!(bones.iter().any(|b| b.name == name), "缺少牙骨 {name}");
        return Ok(vec![
            vec![WeightRow {
                bone: index(name)?,
                weight: 1.
            }];
            part.vertex_count
        ]);
    }
    let mut segments = Vec::new();
    for name in TONGUE {
        index(name)?;
        let b = bones
            .iter()
            .find(|b| b.name == name)
            .with_context(|| format!("缺少舌骨 {name}"))?;
        // Stretch To rest_length describes a constraint, not the bind segment.
        let [head, tail] = rest_segments
            .get(name)
            .with_context(|| format!("缺少绑定骨段 {name}"))?
            .map(Vec3::from_array);
        ensure!(
            head.abs_diff_eq(glam::Mat4::from_cols_array(&b.rest).w_axis.truncate(), 1e-5),
            "舌骨静止位置不一致 {name}"
        );
        segments.push((name, head, tail));
    }
    let modifier = modifier.context("舌头绑定缺少转移时骨架变形数据")?;
    let source = jaw_heat::bind_selection(&part.positions, &part.triangles, &segments)?;
    let skin = modifier.transfer(&part.positions, &source)?;
    skin.into_iter()
        .map(|row| {
            row.into_iter()
                .map(|(name, w)| {
                    Ok(WeightRow {
                        bone: index(&name)?,
                        weight: w as f32,
                    })
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{
        constraint_pose::PoseGraph, expression_file::ExpressionFile, morph_bake::bake_with_palette,
    };
    use serde::Deserialize;
    use std::{env, fs, path::PathBuf};
    #[derive(Deserialize)]
    struct Object {
        group: String,
        positions: Vec<[f32; 3]>,
        triangles: Vec<[u32; 3]>,
        weights: Vec<Vec<WeightRow>>,
    }
    #[derive(Deserialize)]
    struct Fixture {
        bones: Vec<BoneInput>,
        palette: Vec<String>,
        labels: Vec<String>,
        objects: Vec<Object>,
    }

    #[test]
    #[ignore = "requires isolated Blender oral samples"]
    fn oral_tracks() -> Result<()> {
        let path = PathBuf::from(env::var_os("FACEIT_ORAL_SAMPLE").context("FACEIT_ORAL_SAMPLE")?);
        let data: Fixture = serde_json::from_slice(&fs::read(&path)?)?;
        let action = ExpressionFile::parse(&fs::read(
            env::var_os("FACEIT_CLASSIC_ACTION").context("FACEIT_CLASSIC_ACTION")?,
        )?)?;
        let bones = if let Ok(name) = env::var("FACEIT_APPLIED_MODEL") {
            crate::face::rig_fit::PlacedRig::sample_applied(
                path.parent().context("缺少样本目录")?,
                &name,
            )?
        } else {
            data.bones
        };
        let mut parts = Vec::new();
        for (i, obj) in data.objects.into_iter().enumerate() {
            let kind = [
                MouthKind::TeethUpper,
                MouthKind::TeethLower,
                MouthKind::Tongue,
            ]
            .into_iter()
            .find(|k| k.faceit_group() == obj.group)
            .context("未知口腔部件")?;
            let part = MouthPart {
                kind,
                node: obj.group,
                primitive: i,
                gpu_base: 0,
                vertex_count: obj.positions.len(),
                positions: obj.positions.into_iter().map(Vec3::from_array).collect(),
                triangles: obj.triangles,
            };
            let segments = if kind == MouthKind::Tongue {
                let prefix = PathBuf::from(env::var("FACEIT_STAGE_PREFIX")?);
                crate::face::rig_fit::PlacedRig::sample_bind_segments(
                    prefix.parent().context("缺少样本目录")?,
                    prefix
                        .file_stem()
                        .and_then(|x| x.to_str())
                        .context("缺少样本名")?,
                )?
            } else {
                BindSegments::new()
            };
            let modifier = if kind == MouthKind::Tongue {
                if let Ok(name) = env::var("FACEIT_APPLIED_MODEL") {
                    let root = path.parent().context("缺少样本目录")?;
                    Some(crate::face::rig_fit::PlacedRig::sample_binding(root, &name)?.2)
                } else {
                    Some(jaw_heat::BindModifier::fixture()?)
                }
            } else {
                None
            };
            let weights = bind_oral(&part, &bones, &data.palette, &segments, modifier.as_ref())?;
            assert_eq!(weights.len(), obj.weights.len());
            let mut peak = 0f32;
            let keys: Vec<_> = part
                .positions
                .iter()
                .map(|p| p.to_array().map(f32::to_bits))
                .collect();
            let mut counts = std::collections::HashMap::new();
            for key in &keys {
                *counts.entry(key).or_insert(0usize) += 1;
            }
            let mut by_group = [0f32; 2];
            for ((a, b), key) in weights.iter().zip(&obj.weights).zip(&keys) {
                let group = usize::from(counts[key] > 1);
                for w in a.iter().chain(b) {
                    let value = |row: &[WeightRow]| {
                        row.iter()
                            .find(|v| v.bone == w.bone)
                            .map_or(0., |v| v.weight)
                    };
                    by_group[group] = by_group[group].max((value(a) - value(b)).abs());
                    peak = peak.max(by_group[group]);
                }
            }
            println!(
                "{} weight peak {peak} [unique, coincident] {by_group:?}",
                part.node
            );
            parts.push((part, weights, obj.weights, peak));
        }
        ensure!(!parts.is_empty());
        let graph = PoseGraph::compile(bones)?;
        let frames = graph.classic_local_peaks(&action)?;
        assert_eq!(frames.len(), 53);
        assert!(frames.iter().map(|f| &f.label).eq(&data.labels));
        let table = graph.pose_table(&data.palette, &frames)?;
        let mut all_ok = true;
        for (part, weights, reference, weight_peak) in parts {
            let bytes = fs::read(path.with_extension(format!("{}.f32", part.primitive)))?;
            let stride = part.vertex_count * 12;
            assert_eq!(bytes.len(), stride * frames.len());
            for (source, skin) in [("reference", reference), ("rust", weights)] {
                let baked =
                    bake_with_palette(&part.positions, &skin, &data.palette, &table, 0., &[])?;
                assert_eq!(baked.shapes.len(), frames.len());
                let mut worst = (0f32, "", 0usize);
                for (shape, block) in baked.shapes.iter().zip(bytes.chunks_exact(stride)) {
                    let mut positions = part.positions.clone();
                    for d in &shape.deltas {
                        positions[d.vertex as usize] += Vec3::from_array(d.delta);
                    }
                    for (i, (p, v)) in positions.iter().zip(block.chunks_exact(12)).enumerate() {
                        let target = Vec3::from_array(std::array::from_fn(|j| {
                            f32::from_le_bytes(v[j * 4..j * 4 + 4].try_into().unwrap())
                        }));
                        let err = p.distance(target);
                        ensure!(err.is_finite());
                        if err > worst.0 {
                            worst = (err, &shape.name, i);
                        }
                    }
                }
                println!("{} {source} peak {worst:?}", part.node);
                all_ok &= worst.0 < 1e-5 && weight_peak < 1e-5;
            }
        }
        ensure!(all_ok, "牙舌权重或轨迹超差");
        Ok(())
    }
}
