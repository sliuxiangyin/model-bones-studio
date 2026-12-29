//! GLB 写出核心：ARP 皮肤、网格属性、形态键缓冲与 glTF 装配。
//! 生产 `build_with_pages` 与夹具回读共用同一写出路径。

use super::skin::{self, SkinPlan};
use super::source_targets::SourceTargets;
use crate::arp::body_export::{BodyExport, SKIN_NAME};
use crate::face::morph::{MORPH_NORMAL_OFFSET, MorphRuntime};
use crate::loader::{MeshPart, Vertex};
use crate::skeleton::DraftSkeleton;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) struct Buffers {
    pub bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Buffers {
    pub(super) fn from_source(original: &Value, bin: Vec<u8>) -> Result<Self> {
        Ok(Self {
            bin,
            views: original["bufferViews"]
                .as_array()
                .context("缺少 bufferViews")?
                .clone(),
            accessors: original["accessors"]
                .as_array()
                .context("缺少 accessors")?
                .clone(),
        })
    }

    pub(super) fn accessor<T: bytemuck::Pod>(&mut self, data: &[T], component: u32, kind: &str) -> usize {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytemuck::cast_slice(data));
        let view = self.views.len();
        self.views
            .push(json!({"buffer":0,"byteOffset":offset,"byteLength":self.bin.len()-offset}));
        let index = self.accessors.len();
        self.accessors.push(
            json!({"bufferView":view,"componentType":component,"type":kind,"count":data.len()}),
        );
        index
    }

    pub(super) fn positions(&mut self, data: &[[f32; 3]]) -> usize {
        let index = self.accessor(data, 5126, "VEC3");
        let mut min = glam::Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for v in data {
            min = min.min(glam::Vec3::from_array(*v));
            max = max.max(glam::Vec3::from_array(*v));
        }
        self.accessors[index]["min"] = json!(min.to_array());
        self.accessors[index]["max"] = json!(max.to_array());
        index
    }
}

/// 一次 GLB 写出的全部输入。
pub(super) struct GlbScene {
    pub original: Value,
    pub buffers: Buffers,
    pub preserved: Option<SourceTargets>,
    pub parts: Vec<MeshPart>,
    pub vertices: Vec<Vertex>,
    pub pages: Vec<MorphRuntime>,
    pub body: BodyExport,
    pub legacy: Option<Arc<DraftSkeleton>>,
    pub pending: Vec<String>,
}

/// 每部件在 `body_mesh.positions` 中的起始下标（非身体部件为 `None`）。
fn body_bases(parts: &[MeshPart], body_count: usize) -> Result<Vec<Option<usize>>> {
    let mut bases = Vec::with_capacity(parts.len());
    let mut cursor = 0usize;
    for part in parts {
        if part.is_body {
            bases.push(Some(cursor));
            cursor += part.vertex_count;
        } else {
            bases.push(None);
        }
    }
    ensure!(
        cursor == body_count,
        "身体部件顶点总数 {cursor} 与身体网格 {body_count} 不符"
    );
    Ok(bases)
}

/// 逐顶点 JOINTS_0 / WEIGHTS_0：主体取 ARP 契约，非主体保留旧 SHA 关节引用。
fn skin_rows(
    part: &MeshPart,
    vertices: &[Vertex],
    base: Option<usize>,
    body: &BodyExport,
    plan: &SkinPlan,
) -> Result<(Vec<[u16; 4]>, Vec<[f32; 4]>)> {
    let mut joints = Vec::with_capacity(vertices.len());
    let mut weights = Vec::with_capacity(vertices.len());
    if part.is_body {
        let base = base.context("主体部件缺少身体网格偏移")?;
        for local in 0..vertices.len() {
            let index = base + local;
            let row = *body.joints.get(index).context("身体顶点超出蒙皮契约")?;
            let weight = *body.weights.get(index).context("身体权重超出蒙皮契约")?;
            ensure!(
                row.iter().all(|&j| (j as usize) < plan.arp_count),
                "部件 {} 顶点 {local} 关节下标超出 ARP 骨数",
                part.node
            );
            joints.push(row);
            weights.push(weight);
        }
        return Ok((joints, weights));
    }
    for vertex in vertices {
        let mut row = [0u16; 4];
        for slot in 0..4 {
            let old = vertex.joints[slot] as usize;
            let mapped = plan
                .legacy_map
                .get(old)
                .copied()
                .filter(|&index| index != usize::MAX);
            let new = match mapped {
                Some(index) => index,
                // 零权重填充槽指向的旧骨可能未纳入闭包（如 padding 用旧 root）：
                // 落到第一根 legacy 关节（权重为 0 不影响蒙皮），保持非身体行
                // 全部引用 legacy 关节。
                None if vertex.weights[slot] == 0.0 => {
                    ensure!(
                        plan.legacy_count > 0,
                        "部件 {} 的零权重槽没有可用 legacy 关节",
                        part.node
                    );
                    plan.arp_count
                }
                None => anyhow::bail!(
                    "部件 {} 引用了未纳入皮肤的旧骨 {old}",
                    part.node
                ),
            };
            row[slot] = u16::try_from(new).context("关节下标超出 u16")?;
        }
        joints.push(row);
        weights.push(vertex.weights);
    }
    Ok((joints, weights))
}

pub(super) fn write(scene: GlbScene) -> Result<(Value, Vec<u8>)> {
    let GlbScene {
        original,
        mut buffers,
        preserved,
        parts,
        vertices,
        pages,
        body,
        legacy,
        pending,
    } = scene;
    let plan = skin::plan(&body, legacy.as_deref(), &parts, &vertices)?;
    let inverse_index = buffers.accessor(&plan.inverse, 5126, "MAT4");
    let skin = json!({
        "name": SKIN_NAME,
        "skeleton": plan.skeleton,
        "joints": plan.joints,
        "inverseBindMatrices": inverse_index
    });
    let mut nodes = plan.nodes.clone();
    let mut roots = plan.roots.clone();
    let names: Vec<String> = pages
        .iter()
        .flat_map(|rt| rt.names.iter().skip(1).cloned())
        .collect();
    let mut used = vec![false; names.len()];
    let mut meshes = Vec::new();
    let bases = body_bases(&parts, body.joints.len())?;
    for (part_index, part) in parts.iter().enumerate() {
        if part.index_count == 0 {
            continue;
        }
        let part_vertices =
            &vertices[part.vertex_start..part.vertex_start + part.vertex_count];
        let mesh_index = original["nodes"][part.source_node]["mesh"]
            .as_u64()
            .context("缺少源网格")? as usize;
        let mut primitive = original["meshes"][mesh_index]["primitives"][part.primitive].clone();
        ensure!(
            primitive.get("extensions").is_none(),
            "尚不支持带扩展的图元"
        );
        primitive.as_object_mut().unwrap().remove("targets");
        let attributes = primitive["attributes"]
            .as_object_mut()
            .context("缺少顶点属性")?;
        attributes.retain(|key, _| {
            !key.starts_with("JOINTS_") && !key.starts_with("WEIGHTS_") && key != "TANGENT"
        });
        attributes.insert(
            "POSITION".into(),
            json!(buffers.positions(
                &part_vertices.iter().map(|v| v.position).collect::<Vec<_>>()
            )),
        );
        attributes.insert(
            "NORMAL".into(),
            json!(buffers.accessor(
                &part_vertices.iter().map(|v| v.normal).collect::<Vec<_>>(),
                5126,
                "VEC3"
            )),
        );
        let (joints, weights) = skin_rows(
            part,
            part_vertices,
            bases.get(part_index).copied().flatten(),
            &body,
            &plan,
        )?;
        attributes.insert(
            "JOINTS_0".into(),
            json!(buffers.accessor(&joints, 5123, "VEC4")),
        );
        attributes.insert(
            "WEIGHTS_0".into(),
            json!(buffers.accessor(&weights, 5126, "VEC4")),
        );
        let mut mesh = json!({"name": part.node});
        let start = part.vertex_start;
        if pages
            .iter()
            .any(|rt| rt.offsets[start] != rt.offsets[start + part_vertices.len()])
        {
            let mut targets = Vec::new();
            for runtime in &pages {
                for slot in 1..runtime.names.len() {
                    let mut deltas = vec![[0.0; 3]; part_vertices.len()];
                    let mut normals = None;
                    for (offset, delta) in deltas.iter_mut().enumerate() {
                        let i = part.vertex_start + offset;
                        for entry in &runtime.entries
                            [runtime.offsets[i] as usize..runtime.offsets[i + 1] as usize]
                        {
                            let id = entry[3] as usize;
                            if id == slot {
                                *delta = [entry[0], entry[2], -entry[1]];
                            } else if id == MORPH_NORMAL_OFFSET + slot {
                                let values =
                                    normals.get_or_insert_with(|| vec![[0.; 3]; part_vertices.len()]);
                                values[offset] = [entry[0], entry[2], -entry[1]];
                            }
                        }
                    }
                    used[targets.len()] |= deltas.iter().any(|v| *v != [0.; 3]);
                    let mut target = json!({"POSITION": buffers.positions(&deltas)});
                    if let Some(values) = normals {
                        target["NORMAL"] = json!(buffers.accessor(&values, 5126, "VEC3"));
                    }
                    targets.push(target);
                }
            }
            primitive["targets"] = json!(targets);
            mesh["weights"] = json!(vec![0f32; names.len()]);
            mesh["extras"] = json!({"targetNames": names});
        }
        if let Some(source) = &preserved {
            source.append(
                part,
                &original["meshes"][mesh_index],
                &mut mesh,
                &mut primitive,
                &mut buffers,
            )?;
        }
        mesh["primitives"] = json!([primitive]);
        roots.push(nodes.len());
        nodes.push(json!({
            "name": part.node,
            "mesh": meshes.len(),
            "skin": 0,
            "extras": {"sourceNode": part.source_node}
        }));
        meshes.push(mesh);
    }
    let missing = body.missing;
    let empty: Vec<_> = names
        .iter()
        .zip(&used)
        .filter_map(|(n, ok)| (!ok).then_some(n))
        .collect();
    ensure!(
        names.is_empty() || used.iter().any(|&ok| ok),
        "工程形态键全部为空，已停止导出"
    );
    let status = if missing.is_empty()
        && !names.is_empty()
        && empty.is_empty()
        && pending.is_empty()
    {
        "complete"
    } else {
        "draft"
    };
    let report = json!({
        "boneCount": plan.arp_count + plan.legacy_count,
        "arpBoneCount": plan.arp_count,
        "legacyBoneCount": plan.legacy_count,
        "skinName": SKIN_NAME,
        "missingBones": missing,
        "targetCount": names.len(),
        "targetNames": names,
        "emptyTargets": empty,
        "pendingParts": pending,
        "status": status
    });
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "Model Bones Studio", "extras": {"quality": report}},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "skins": [skin],
        "meshes": meshes,
        "accessors": buffers.accessors,
        "bufferViews": buffers.views,
        "buffers": [{"byteLength": buffers.bin.len()}]
    });
    for key in [
        "materials",
        "textures",
        "images",
        "samplers",
        "extensionsUsed",
        "extensionsRequired",
    ] {
        if let Some(value) = original.get(key) {
            doc[key] = value.clone();
        }
    }
    let mut text = serde_json::to_vec(&doc)?;
    while text.len() % 4 != 0 {
        text.push(b' ');
    }
    while buffers.bin.len() % 4 != 0 {
        buffers.bin.push(0);
    }
    let length = u32::try_from(28 + text.len() + buffers.bin.len())?;
    let mut file = Vec::with_capacity(length as usize);
    file.extend_from_slice(b"glTF");
    file.extend_from_slice(&2u32.to_le_bytes());
    file.extend_from_slice(&length.to_le_bytes());
    for (kind, bytes) in [(b"JSON", text), (b"BIN\0", buffers.bin)] {
        file.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        file.extend_from_slice(kind);
        file.extend(bytes);
    }
    gltf::Gltf::from_slice(&file).context("导出 GLB 回读失败")?;
    Ok((report, file))
}
