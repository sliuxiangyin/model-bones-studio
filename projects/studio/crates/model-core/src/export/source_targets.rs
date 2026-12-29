//! Keep source morphs when the exporter flattens the GLB node hierarchy.
use super::glb::Buffers;
use super::*;
use std::collections::HashMap;

pub(super) struct SourceTargets {
    document: gltf::Gltf,
    worlds: HashMap<usize, Mat4>,
}

fn collect(node: gltf::Node<'_>, parent: Mat4, worlds: &mut HashMap<usize, Mat4>) -> Result<()> {
    let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
    ensure!(worlds.insert(node.index(), world).is_none(), "重复场景节点");
    for child in node.children() {
        collect(child, world, worlds)?;
    }
    Ok(())
}

fn direction(matrix: Mat4, vector: [f32; 3]) -> Result<Vec3> {
    let v = matrix.transform_vector3(Vec3::from_array(vector));
    ensure!(v.is_finite(), "原始形态键含无效向量");
    Ok(v)
}

fn deltas(
    matrix: Mat4,
    values: impl Iterator<Item = [f32; 3]>,
    count: usize,
    scales: Option<&[f32]>,
) -> Result<Vec<[f32; 3]>> {
    let mut out = Vec::with_capacity(count);
    for (i, value) in values.enumerate() {
        ensure!(i < count, "原始形态键顶点过多");
        let scale = scales.map_or(1., |s| s[i]);
        let v = direction(matrix, value)? / scale;
        ensure!(v.is_finite(), "原始形态键方向无效");
        out.push(v.to_array());
    }
    ensure!(out.len() == count, "原始形态键顶点数不匹配");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translated_scaled_deltas() -> Result<()> {
        let matrix =
            Mat4::from_translation(Vec3::splat(12.)) * Mat4::from_scale(Vec3::new(2., 3., 4.));
        let input = [[1., 2., 3.]];
        assert_eq!(deltas(matrix, input.into_iter(), 1, None)?, [[2., 6., 12.]]);
        assert_eq!(
            deltas(matrix, input.into_iter(), 1, Some(&[2.]))?,
            [[1., 3., 6.]]
        );
        assert!(deltas(matrix, input.into_iter(), 1, Some(&[0.])).is_err());
        Ok(())
    }

    #[test]
    fn preserves_existing_and_rejects_collision() -> Result<()> {
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../workspace/characters/nren-12_preview.glb");
        let character = loader::load_glb(&input)?;
        let part = character.parts.iter().find(|p| p.index_count > 0).unwrap();
        let start = part.vertex_start;
        let count = character.vertices.len();
        let page = |name: &str, x: f32| {
            let mut offsets = vec![0; count + 1];
            offsets[start + 1..].fill(1);
            MorphRuntime {
                names: vec!["neutral".into(), name.into()],
                offsets,
                entries: vec![[x, 0., 0., 1.]],
                max_entries_per_vertex: 1,
                touched_vertices: 1,
            }
        };
        let (_, first) = build_with_pages(&input, character, vec![page("manual", 0.25)])?;
        let temp = std::env::temp_dir().join(format!(
            "studio-preserve-{}-{}.glb",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::File::create_new(&temp)?.write_all(&first)?;
        let run = |name: &str| -> Result<_> {
            build_with_pages(&temp, loader::load_glb(&temp)?, vec![page(name, 0.5)])
        };
        let second = run("new");
        let conflict = run("manual");
        fs::remove_file(&temp)?;
        let (_, file) = second?;
        assert!(conflict.unwrap_err().to_string().contains("重名"));
        let doc = gltf::Gltf::from_slice(&file)?;
        let mesh = doc.meshes().find(|m| m.weights().is_some()).unwrap();
        let root: Value = serde_json::from_slice(&gltf::binary::Glb::from_slice(&file)?.json)?;
        assert_eq!(
            root["meshes"][mesh.index()]["extras"]["targetNames"],
            json!(["new", "manual"])
        );
        assert_eq!(mesh.weights().unwrap(), &[0., 0.]);
        let prim = mesh.primitives().next().unwrap();
        let values: Vec<_> = prim
            .reader(|_| doc.blob.as_deref())
            .read_morph_targets()
            .map(|(p, _, _)| p.unwrap().next().unwrap()[0])
            .collect();
        assert_eq!(values, [0.5, 0.25]);
        Ok(())
    }
}

impl SourceTargets {
    pub(super) fn load(source: &[u8], root: &Value) -> Result<Option<Self>> {
        if !root["meshes"]
            .as_array()
            .context("缺少网格")?
            .iter()
            .any(|m| {
                m["primitives"]
                    .as_array()
                    .is_some_and(|ps| ps.iter().any(|p| p.get("targets").is_some()))
            })
        {
            return Ok(None);
        }
        let document = gltf::Gltf::from_slice(source)?;
        let scene = document
            .default_scene()
            .or_else(|| document.scenes().next())
            .context("缺少场景")?;
        let mut worlds = HashMap::new();
        for node in scene.nodes() {
            collect(node, Mat4::IDENTITY, &mut worlds)?;
        }
        Ok(Some(Self { document, worlds }))
    }

    pub(super) fn append(
        &self,
        part: &loader::MeshPart,
        source_mesh: &Value,
        mesh: &mut Value,
        primitive: &mut Value,
        buffers: &mut Buffers,
    ) -> Result<()> {
        let Some(raw) = source_mesh["primitives"][part.primitive].get("targets") else {
            return Ok(());
        };
        let raw = raw.as_array().context("原始形态键目录无效")?;
        if raw.is_empty() {
            return Ok(());
        }
        let world = self.worlds[&part.source_node];
        let normal = world.inverse().transpose();
        let src = self
            .document
            .nodes()
            .nth(part.source_node)
            .and_then(|n| n.mesh())
            .and_then(|m| m.primitives().nth(part.primitive))
            .context("缺少原始形态键图元")?;
        let reader = src.reader(|_| self.document.blob.as_deref());
        let count = part.vertex_count;
        let mut names: Vec<String> = mesh["extras"]
            .get("targetNames")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or_default();
        let original: Vec<String> = source_mesh["extras"]
            .get("targetNames")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?
            .unwrap_or_else(|| vec![String::new(); raw.len()]);
        ensure!(
            original.len() == raw.len(),
            "{} 原始形态键名称数不匹配",
            part.node
        );
        for name in original {
            ensure!(
                name.is_empty() || !names.contains(&name),
                "{} 的原有形态键「{}」重名，已停止导出以保护原件",
                part.node,
                name
            );
            names.push(name);
        }
        let mut normal_scales = None;
        let mut tangent_scales = None;
        if raw.iter().any(|v| v.get("NORMAL").is_some()) {
            let scales = reader
                .read_normals()
                .context("缺少基础法线")?
                .map(|n| Ok(direction(normal, n)?.length()))
                .collect::<Result<Vec<_>>>()?;
            ensure!(scales.len() == count, "法线数量异常");
            normal_scales = Some(scales);
        }
        if raw.iter().any(|v| v.get("TANGENT").is_some()) {
            let mut scales = Vec::new();
            let mut base = Vec::new();
            for [x, y, z, w] in reader.read_tangents().context("缺少基础切线")? {
                let t = direction(world, [x, y, z])?;
                scales.push(t.length());
                base.push(
                    t.normalize()
                        .extend(w * world.determinant().signum())
                        .to_array(),
                );
            }
            ensure!(base.len() == count, "切线数量异常");
            primitive["attributes"]["TANGENT"] = json!(buffers.accessor(&base, 5126, "VEC4"));
            tangent_scales = Some(scales);
        }
        let mut targets = primitive
            .get_mut("targets")
            .map(Value::take)
            .and_then(|v| match v {
                Value::Array(a) => Some(a),
                _ => None,
            })
            .unwrap_or_default();
        for (i, (p, n, t)) in reader.read_morph_targets().enumerate() {
            let mut target = json!({});
            if let Some(values) = p {
                target["POSITION"] = json!(buffers.positions(&deltas(world, values, count, None)?));
            }
            if let Some(values) = n {
                target["NORMAL"] = json!(buffers.accessor(
                    &deltas(normal, values, count, normal_scales.as_deref())?,
                    5126,
                    "VEC3"
                ));
            }
            if let Some(values) = t {
                target["TANGENT"] = json!(buffers.accessor(
                    &deltas(world, values, count, tangent_scales.as_deref())?,
                    5126,
                    "VEC3"
                ));
            }
            ensure!(
                target.as_object().unwrap().len()
                    == raw[i].as_object().context("无效形态键")?.len()
                    && target != json!({}),
                "原有形态键含不支持的属性"
            );
            targets.push(target);
        }
        ensure!(targets.len() == names.len(), "原有形态键回写数量异常");
        primitive["targets"] = Value::Array(targets);
        mesh["weights"] = json!(vec![0f32; names.len()]);
        mesh["extras"]["targetNames"] = json!(names);
        Ok(())
    }
}
