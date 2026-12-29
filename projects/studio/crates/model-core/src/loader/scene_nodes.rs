use super::*;

/// 导出 GLB 时每个部件被写成独立 mesh node，并用 `extras.sourceNode` 指回原节点；
/// 重新加载时把同源节点合并为一个主体候选，避免只选中拆分后的其中一个部件。
fn source_node_key(node: &gltf::Node<'_>) -> Option<u64> {
    let raw = node.extras().as_ref()?;
    let value: serde_json::Value = serde_json::from_str(raw.get()).ok()?;
    value.get("sourceNode")?.as_u64()
}

struct BodyCandidate {
    indices: Vec<usize>,
    name: String,
    low: f32,
    high: f32,
    marker: Option<u64>,
}

fn merge_candidates(nodes: Vec<BodyCandidate>) -> Vec<BodyCandidate> {
    let mut merged: Vec<BodyCandidate> = Vec::new();
    for node in nodes {
        let existing = node.marker.and_then(|marker| {
            merged
                .iter_mut()
                .find(|candidate| candidate.marker == Some(marker))
        });
        match existing {
            Some(candidate) => {
                candidate.indices.push(node.indices[0]);
                candidate.low = candidate.low.min(node.low);
                candidate.high = candidate.high.max(node.high);
            }
            None => merged.push(node),
        }
    }
    merged
}

pub(super) fn select_body(scene: &gltf::Scene<'_>) -> Result<Vec<usize>> {
    let mut stack: Vec<_> = scene.nodes().map(|node| (node, Mat4::IDENTITY)).collect();
    let mut raw = Vec::new();
    while let Some((node, parent)) = stack.pop() {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        stack.extend(node.children().map(|child| (child, world)));
        let Some(mesh) = node.mesh() else { continue };
        let mut low = f32::INFINITY;
        let mut high = f32::NEG_INFINITY;
        for primitive in mesh
            .primitives()
            .filter(|p| p.mode() == gltf::mesh::Mode::Triangles)
        {
            let bounds = primitive.bounding_box();
            for x in [bounds.min[0], bounds.max[0]] {
                for y in [bounds.min[1], bounds.max[1]] {
                    for z in [bounds.min[2], bounds.max[2]] {
                        let height = world.transform_point3(Vec3::new(x, y, z)).y;
                        low = low.min(height);
                        high = high.max(height);
                    }
                }
            }
        }
        if high > low {
            raw.push(BodyCandidate {
                indices: vec![node.index()],
                name: node.name().unwrap_or_default().to_string(),
                low,
                high,
                marker: source_node_key(&node),
            });
        }
    }
    let grouped: Vec<_> = merge_candidates(raw)
        .into_iter()
        .filter(|candidate| candidate.high > candidate.low)
        .map(|candidate| (candidate.indices, candidate.name, candidate.high - candidate.low))
        .collect();
    let mut candidates = grouped;
    if let Some(index) = crate::runtime::BODY_NODE_INDEX.get() {
        let selected = candidates
            .iter()
            .find(|c| c.0.contains(index))
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "指定节点 {index} 不含有效主体网格。候选: {:?}",
                    candidates
                )
            })?;
        return Ok(selected.0.clone());
    }
    candidates.sort_by(|a, b| b.2.total_cmp(&a.2));
    let max = candidates
        .first()
        .ok_or_else(|| anyhow!("场景缺少有高度的三角网格"))?
        .2;
    let named: Vec<_> = candidates
        .iter()
        .filter(|(_, name, height)| {
            *height >= 0.7 * max
                && (*name == BODY_NODE_NAME
                    || ["body", "bodymesh", "human", "身体"]
                        .iter()
                        .any(|key| name.eq_ignore_ascii_case(key)))
        })
        .collect();
    if named.len() == 1 {
        return Ok(named[0].0.clone());
    }
    anyhow::ensure!(
        candidates.get(1).is_none_or(|next| next.2 < 0.85 * max),
        "主体候选高度接近，请用 --body-node 指定节点编号（当前仅命令行支持）。候选: {:?}",
        candidates
    );
    Ok(candidates[0].0.clone())
}

pub(super) fn append_node(
    node: gltf::Node<'_>,
    body: &[usize],
    parent: Mat4,
    blob: &[u8],
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    body_points: &mut Vec<Vec3>,
    body_triangles: &mut Vec<[u32; 3]>,
    body_ranges: &mut Vec<(u32, usize, usize)>,
    parts: &mut Vec<MeshPart>,
    registry: &mut ComponentRegistry,
) -> Result<()> {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let transform = parent * local;
    let fallback = format!("node_{}", node.index());
    let node_name = node.name().unwrap_or(&fallback);
    let is_body_mesh = body.contains(&node.index());
    if let Some(mesh) = node.mesh() {
        // Components are node-level: every primitive of this node shares one id.
        let component_id = registry.id_for(node.index(), node_name);
        let node_name = &registry.names[component_id as usize - 1];
        for (primitive_index, primitive) in mesh.primitives().enumerate() {
            if primitive.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let reader = primitive.reader(|buffer| {
                if buffer.index() == 0 {
                    Some(blob)
                } else {
                    None
                }
            });
            let positions = reader
                .read_positions()
                .ok_or_else(|| anyhow!("primitive is missing vertex positions"))?
                .collect::<Vec<_>>();
            let normals = reader.read_normals().map(|items| items.collect::<Vec<_>>());
            let colors = reader
                .read_colors(0)
                .map(|items| items.into_rgba_f32().collect::<Vec<_>>());
            let uvs = reader
                .read_tex_coords(0)
                .map(|items| items.into_f32().collect::<Vec<_>>());
            let pbr = primitive.material().pbr_metallic_roughness();
            let factor = pbr.base_color_factor();
            let cutoff = match primitive.material().alpha_mode() {
                gltf::material::AlphaMode::Opaque => -2.0,
                gltf::material::AlphaMode::Blend => -1.0,
                gltf::material::AlphaMode::Mask => {
                    primitive.material().alpha_cutoff().unwrap_or(0.5).max(0.0)
                }
            };
            let (tex_layer, material) = match pbr.base_color_texture() {
                Some(info) => (info.texture().source().index() as u32, factor),
                None => (NO_TEXTURE_LAYER, factor),
            };
            let base = vertices.len() as u32;
            let body_base = body_points.len();
            let index_start = indices.len();
            let mut part_min = Vec3::splat(f32::INFINITY);
            let mut part_max = Vec3::splat(f32::NEG_INFINITY);
            let normal_matrix = transform.inverse().transpose();
            for (i, position) in positions.iter().enumerate() {
                let p = transform.transform_point3(Vec3::from_array(*position));
                part_min = part_min.min(p);
                part_max = part_max.max(p);
                if is_body_mesh {
                    // GLB is Y-up; convert the selected body mesh back to SHA's Z-up frame.
                    body_points.push(Vec3::new(p.x, -p.z, p.y));
                }
                let n = normals
                    .as_ref()
                    .and_then(|values| values.get(i))
                    .copied()
                    .map(Vec3::from_array)
                    .unwrap_or(Vec3::Y);
                let n = normal_matrix.transform_vector3(n).normalize_or_zero();
                // Root-bound placeholder; body vertices are backfilled with
                // real weights after the solver runs.
                let mut vertex = Vertex::bound_to_root(0);
                vertex.position = p.to_array();
                vertex.normal = n.to_array();
                // COLOR_0 and factor are linear. The shader applies the sampled texture once.
                let tint = colors
                    .as_ref()
                    .and_then(|v| v.get(i))
                    .copied()
                    .unwrap_or([1.; 4]);
                vertex.color = std::array::from_fn(|k| material[k] * tint[k]);
                vertex.alpha_cutoff = cutoff;
                vertex.uv = uvs
                    .as_ref()
                    .and_then(|values| values.get(i))
                    .copied()
                    .unwrap_or([0.0, 0.0]);
                vertex.tex_layer = tex_layer;
                vertex.part_id = component_id;
                vertices.push(vertex);
            }
            if is_body_mesh {
                body_ranges.push((base, positions.len(), body_base));
            }
            if let Some(source_indices) = reader.read_indices() {
                let source: Vec<u32> = source_indices.into_u32().collect();
                indices.extend(source.iter().map(|&i| base + i));
                if is_body_mesh {
                    for triangle in source.chunks_exact(3) {
                        body_triangles.push([
                            body_base as u32 + triangle[0],
                            body_base as u32 + triangle[1],
                            body_base as u32 + triangle[2],
                        ]);
                    }
                }
            } else {
                let count = positions.len() as u32;
                indices.extend((0..count).map(|i| base + i));
                if is_body_mesh {
                    for start in (0..count).step_by(3) {
                        if start + 2 < count {
                            body_triangles.push([
                                body_base as u32 + start,
                                body_base as u32 + start + 1,
                                body_base as u32 + start + 2,
                            ]);
                        }
                    }
                }
            }
            parts.push(MeshPart {
                source_node: node.index(),
                is_body: is_body_mesh,
                node: node_name.to_string(),
                primitive: primitive_index,
                index_start,
                index_count: indices.len() - index_start,
                vertex_start: base as usize,
                vertex_count: positions.len(),
                min: part_min,
                max: part_max,
            });
        }
    }
    for child in node.children() {
        append_node(
            child,
            body,
            transform,
            blob,
            vertices,
            indices,
            body_points,
            body_triangles,
            body_ranges,
            parts,
            registry,
        )?;
    }
    Ok(())
}
