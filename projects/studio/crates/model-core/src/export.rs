//! Write the evaluated rest mesh and SHA skin as a self-contained GLB.
use crate::{
    config::BoneName,
    face::morph::{MORPH_NORMAL_OFFSET, MorphRuntime},
    loader,
    pose::RigBind,
};
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

mod source_targets;

struct Buffers {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}
impl Buffers {
    fn accessor<T: bytemuck::Pod>(&mut self, data: &[T], component: u32, kind: &str) -> usize {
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
    fn positions(&mut self, data: &[[f32; 3]]) -> usize {
        let index = self.accessor(data, 5126, "VEC3");
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for v in data {
            min = min.min(Vec3::from_array(*v));
            max = max.max(Vec3::from_array(*v));
        }
        self.accessors[index]["min"] = json!(min.to_array());
        self.accessors[index]["max"] = json!(max.to_array());
        index
    }
}

pub fn export_glb(input: &Path, output: &Path) -> Result<Value> {
    export_checked(input, output, None)
}

pub fn export_checked(input: &Path, output: &Path, expected: Option<&[String]>) -> Result<Value> {
    ensure!(!output.try_exists()?, "输出文件已存在，请指定新路径");
    let (report, file) = build_glb(input)?;
    if let Some(names) = expected {
        ensure!(
            !names.is_empty() && report["targetNames"] == json!(names),
            "工程形态键与选择不一致，请重新生成"
        );
        ensure!(
            report["missingBones"] == json!([]) && report["boneCount"] == 60,
            "身体骨架与 60 骨要求不符，实际 {} 骨，缺失 {}，未导出",
            report["boneCount"],
            report["missingBones"]
        );
    }
    let mut output_file = fs::File::create_new(output)?;
    if let Err(error) = output_file
        .write_all(&file)
        .and_then(|_| output_file.sync_all())
    {
        drop(output_file);
        fs::remove_file(output)?;
        return Err(error.into());
    }
    Ok(report)
}

fn build_glb(input: &Path) -> Result<(Value, Vec<u8>)> {
    let character = loader::load_glb(input)?;
    let pages = project_pages(input, &character)?;
    build_with_pages(input, character, pages)
}

fn project_pages(input: &Path, character: &loader::LoadedCharacter) -> Result<Vec<MorphRuntime>> {
    use crate::{
        annotation::{face_annotation_points, lip_sides},
        face::{expression_set::ExpressionBatch, faceit::load_document},
        loader::expression_preview::{PreviewGeometry, unpack},
        project::{Group, paths_for},
    };
    let path = paths_for(input)?.file(Group::Morphs, "face-shapes-selected.bin");
    if !path.try_exists()? {
        return Ok(Vec::new());
    }
    let bytes = fs::read(path)?;
    let pages = unpack(&bytes)?;
    let plan = ExpressionBatch::plan(&pages.iter().map(|p| p.0).collect::<Vec<_>>())?;
    let mut rows = face_annotation_points(&load_document(input)?.context("缺少已保存的面部标注")?);
    lip_sides::append(input, &mut rows)?;
    let loc = loader::mouth::build_faceit_locators(character);
    let shell = loader::welded_head_shell(character).context("缺少形态键头壳")?;
    let geometry = PreviewGeometry::capture(character, shell).context("面部部件不完整")?;
    pages
        .into_iter()
        .zip(plan)
        .map(|((set, page), batch)| {
            let mut rt = geometry.decode_shapes(&rows, &loc, set, page)?;
            ensure!(
                rt.names.len() == batch.names.len() + 1 && rt.names[0] == "neutral",
                "形态键目录异常"
            );
            rt.names[1..].clone_from_slice(&batch.names);
            Ok(rt)
        })
        .collect()
}

fn build_with_pages(
    input: &Path,
    character: loader::LoadedCharacter,
    mut pages: Vec<MorphRuntime>,
) -> Result<(Value, Vec<u8>)> {
    let source = fs::read(input)?;
    let glb = gltf::binary::Glb::from_slice(&source)?;
    let original: Value = serde_json::from_slice(&glb.json)?;
    ensure!(
        original["buffers"]
            .as_array()
            .is_some_and(|b| b.len() == 1 && b[0].get("uri").is_none()),
        "导出要求单个内嵌二进制缓冲"
    );
    ensure!(
        !original["images"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|image| image.get("uri").is_some()),
        "导出要求内嵌贴图"
    );
    let preserved = source_targets::SourceTargets::load(&source, &original)?;
    let mut buffers = Buffers {
        bin: glb.bin.context("缺少二进制数据")?.into_owned(),
        views: original["bufferViews"]
            .as_array()
            .context("缺少 bufferViews")?
            .clone(),
        accessors: original["accessors"]
            .as_array()
            .context("缺少 accessors")?
            .clone(),
    };
    let bind = RigBind::build(&character.skeleton);
    let basis = Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let bones = &character.skeleton.bones;
    let world: Vec<_> = bones
        .iter()
        .map(|b| basis * Mat4::from_translation(b.head) * Mat4::from_mat3(b.axes))
        .collect();
    let mut nodes = Vec::new();
    let mut roots = Vec::new();
    for (i, bone) in bones.iter().enumerate() {
        let local = bind.parent_index[i].map_or(world[i], |p| world[p].inverse() * world[i]);
        let (_, rotation, translation) = local.to_scale_rotation_translation();
        let mut node = json!({"name":bone.name,"translation":translation.to_array(),"rotation":rotation.normalize().to_array(),"extras":{"deform":bone.deform}});
        let children: Vec<_> = (0..bones.len())
            .filter(|&child| bind.parent_index[child] == Some(i))
            .collect();
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        if bind.parent_index[i].is_none() {
            roots.push(i);
        }
        nodes.push(node);
    }
    ensure!(roots.len() == 1, "草稿必须有一个根骨");
    let inverse: Vec<_> = world.iter().map(|m| m.inverse().to_cols_array()).collect();
    let skin = json!({"name":"SHA Skeleton","skeleton":roots[0],"joints":(0..bones.len()).collect::<Vec<_>>(),"inverseBindMatrices":buffers.accessor(&inverse,5126,"MAT4")});
    let names: Vec<_> = pages
        .iter()
        .flat_map(|rt| rt.names.iter().skip(1).cloned())
        .collect();
    let mut used = vec![false; names.len()];
    let mut meshes = Vec::new();
    if !pages.is_empty() {
        let (base, map) = loader::head_shell_morph_map(&character).context("缺少头壳")?;
        let head = character
            .parts
            .iter()
            .find(|p| p.vertex_start == base && p.vertex_count == map.len())
            .context("头壳图元不匹配")?;
        for rt in &mut pages {
            ensure!(
                rt.offsets.len() == character.vertices.len() + 1,
                "导出顶点数不匹配"
            );
            rt.add_blink_normals(
                &character.vertices[base..base + map.len()],
                &character.indices[head.index_start..head.index_start + head.index_count],
                base,
            );
        }
    }
    for part in &character.parts {
        if part.index_count == 0 {
            continue;
        }
        let vertices =
            &character.vertices[part.vertex_start..part.vertex_start + part.vertex_count];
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
            json!(buffers.positions(&vertices.iter().map(|v| v.position).collect::<Vec<_>>())),
        );
        attributes.insert(
            "NORMAL".into(),
            json!(buffers.accessor(
                &vertices.iter().map(|v| v.normal).collect::<Vec<_>>(),
                5126,
                "VEC3"
            )),
        );
        let joints: Vec<_> = vertices
            .iter()
            .map(|v| v.joints.map(|j| j as u16))
            .collect();
        attributes.insert(
            "JOINTS_0".into(),
            json!(buffers.accessor(&joints, 5123, "VEC4")),
        );
        attributes.insert(
            "WEIGHTS_0".into(),
            json!(buffers.accessor(
                &vertices.iter().map(|v| v.weights).collect::<Vec<_>>(),
                5126,
                "VEC4"
            )),
        );
        let mut mesh = json!({"name":part.node});
        let start = part.vertex_start;
        if pages
            .iter()
            .any(|rt| rt.offsets[start] != rt.offsets[start + vertices.len()])
        {
            let mut targets = Vec::new();
            for runtime in &pages {
                for slot in 1..runtime.names.len() {
                    let mut deltas = vec![[0.0; 3]; vertices.len()];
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
                                    normals.get_or_insert_with(|| vec![[0.; 3]; vertices.len()]);
                                values[offset] = [entry[0], entry[2], -entry[1]];
                            }
                        }
                    }
                    used[targets.len()] |= deltas.iter().any(|v| *v != [0.; 3]);
                    let mut target = json!({"POSITION":buffers.positions(&deltas)});
                    if let Some(values) = normals {
                        target["NORMAL"] = json!(buffers.accessor(&values, 5126, "VEC3"));
                    }
                    targets.push(target);
                }
            }
            primitive["targets"] = json!(targets);
            mesh["weights"] = json!(vec![0f32; names.len()]);
            mesh["extras"] = json!({"targetNames":names});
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
        nodes.push(json!({"name":part.node,"mesh":meshes.len(),"skin":0}));
        meshes.push(mesh);
    }
    let missing: Vec<_> = BoneName::ALL
        .iter()
        .map(|b| b.as_str())
        .filter(|name| bind.bone_index(name).is_none())
        .collect();
    let pending: Vec<_> = character
        .classifications
        .iter()
        .filter(|p| !p.confirmed)
        .map(|p| format!("{}#{}", p.node, p.primitive))
        .collect();
    let empty: Vec<_> = names
        .iter()
        .zip(&used)
        .filter_map(|(n, ok)| (!ok).then_some(n))
        .collect();
    ensure!(
        names.is_empty() || used.iter().any(|&ok| ok),
        "工程形态键全部为空，已停止导出"
    );
    let report = json!({"boneCount":bones.len(),"missingBones":missing,"targetCount":names.len(),"targetNames":names,"emptyTargets":empty,"pendingParts":pending,"status":if missing.is_empty() && !names.is_empty() && empty.is_empty() && pending.is_empty() {"complete"}else{"draft"}});
    let mut doc = json!({"asset":{"version":"2.0","generator":"Model Bones Studio","extras":{"quality":report}},"scene":0,"scenes":[{"nodes":roots}],"nodes":nodes,"skins":[skin],"meshes":meshes,"accessors":buffers.accessors,"bufferViews":buffers.views,"buffers":[{"byteLength":buffers.bin.len()}]});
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

#[cfg(test)]
mod verify;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires isolated annotated project and full Classic bake"]
    fn annotated_shapes_roundtrip() -> Result<()> {
        use crate::{
            annotation::{face_annotation_points, lip_sides},
            face::{
                expression_set::{ExpressionBatch, ExpressionSet},
                faceit::load_document,
            },
            loader::expression_preview::{PreviewGeometry, pack},
            project::{Group, WORKDIR_ENV, paths_for},
        };
        let root = Path::new(&std::env::var_os(WORKDIR_ENV).context("需要隔离工作目录")?)
            .canonicalize()?;
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../assets/characters")
            .join(
                std::env::var("FACE_TEST_MODEL").unwrap_or_else(|_| "nren-12_preview.glb".into()),
            );
        let path = paths_for(&input)?.file(Group::Morphs, "face-shapes-selected.bin");
        fs::create_dir_all(path.parent().unwrap())?;
        ensure!(
            path.parent().unwrap().canonicalize()?.starts_with(&root) && !path.try_exists()?,
            "请使用全新隔离副本"
        );
        let mut rows = face_annotation_points(&load_document(&input)?.context("缺少标注")?);
        lip_sides::append(&input, &mut rows)?;
        let mut character = loader::load_glb(&input)?;
        if std::env::var_os("FACE_TEST_UNASSIGN_TONGUE").is_some() {
            use crate::face::parts::PartKind;
            let sidecar = paths_for(&input)?.file(
                Group::Annotations,
                crate::project::files::PART_CLASSIFICATION,
            );
            ensure!(!sidecar.try_exists()?, "测试不覆盖已有部件指定");
            let manual: Vec<_> = character
                .classifications
                .iter()
                .filter(|c| c.kind == PartKind::Tongue)
                .map(|c| (c.node.clone(), c.primitive, PartKind::Unknown))
                .collect();
            ensure!(!manual.is_empty(), "需要原本有舌头的样本");
            loader::write_part_classifications(&input, &character.part_signature, &manual)?;
            character = loader::load_glb(&input)?;
            assert!(
                loader::mouth::build_faceit_locators(&character)
                    .tongue
                    .is_none()
            );
        }
        let loc = loader::mouth::build_faceit_locators(&character);
        let shell = loader::welded_head_shell(&character).context("缺少头壳")?;
        let geometry = PreviewGeometry::capture(&character, shell).context("缺少部件")?;
        let sets = ExpressionSet::ALL;
        let pages = geometry.map_baked_sets(
            &rows,
            &loc,
            &sets,
            |set| eprintln!("{}", set.label()),
            |batch, mesh| Ok((batch, geometry.encode_shapes(&rows, &loc, &mesh)?)),
        )?;
        let bytes = pack(pages)?;
        fs::File::create_new(&path)?.write_all(&bytes)?;
        let expected = ExpressionSet::available(&sets, loc.tongue.is_some());
        let names: Vec<_> = ExpressionBatch::plan(&expected)?
            .into_iter()
            .flat_map(|b| b.names)
            .collect();
        let restored = project_pages(&input, &character)?;
        assert_eq!(
            restored
                .iter()
                .flat_map(|p| &p.names[1..])
                .collect::<Vec<_>>(),
            names.iter().collect::<Vec<_>>()
        );
        eprintln!(
            "工程回读 {} 键，骨架 {:?}",
            names.len(),
            character
                .skeleton
                .bones
                .iter()
                .map(|b| &b.name)
                .collect::<Vec<_>>()
        );
        let output = path.with_extension("glb");
        let report = export_checked(&input, &output, Some(&names))?;
        eprintln!(
            "{} bytes, empty targets {}",
            bytes.len(),
            report["emptyTargets"]
        );
        let file = fs::read(output)?;
        let doc = gltf::Gltf::from_slice(&file)?;
        verify::roundtrip(&input, &file, &doc, &character, &restored, &names)?;
        assert_eq!(doc.skins().count(), 1);
        assert_eq!(doc.skins().next().unwrap().joints().count(), 60);
        let count = if loc.tongue.is_some() { 130 } else { 119 };
        assert_eq!(names.len(), count);
        let mut moved = vec![false; count];
        for mesh in doc.meshes().filter(|m| m.weights().is_some()) {
            assert_eq!(mesh.weights().unwrap(), vec![0.; count]);
            let primitive = mesh.primitives().next().unwrap();
            assert_eq!(primitive.morph_targets().count(), count);
            for (i, (positions, _, _)) in primitive
                .reader(|_| doc.blob.as_deref())
                .read_morph_targets()
                .enumerate()
            {
                for delta in positions.context("缺少形态位移")? {
                    assert!(delta.iter().all(|x| x.is_finite()));
                    moved[i] |= delta != [0.; 3];
                }
            }
        }
        let empty: Vec<_> = names
            .iter()
            .zip(moved)
            .filter_map(|(name, active)| (!active).then_some(name))
            .collect();
        assert_eq!(json!(empty), report["emptyTargets"]);
        assert!(
            empty
                .iter()
                .all(|name| loc.tongue.is_none() && name.as_str() == "tongueOut"),
            "无位移的键 {empty:?}"
        );
        Ok(())
    }

    #[test]
    fn all_presets_glb_roundtrip() -> Result<()> {
        use crate::face::expression_set::{ExpressionBatch, ExpressionSet};
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../assets/characters/nren-12_preview.glb");
        let character = loader::load_glb(&input)?;
        let start = character
            .parts
            .iter()
            .filter(|p| p.index_count > 0 && p.vertex_count > 0)
            .min_by_key(|p| p.vertex_count)
            .unwrap()
            .vertex_start;
        let mut pages = vec![];
        let mut names = vec![];
        for batch in ExpressionBatch::plan(&ExpressionSet::ALL)? {
            let count = batch.names.len() as u32;
            let mut offsets = vec![0; character.vertices.len() + 1];
            offsets[start + 1..].fill(count);
            names.extend(batch.names.clone());
            pages.push(MorphRuntime {
                names: std::iter::once("neutral".into())
                    .chain(batch.names)
                    .collect(),
                offsets,
                entries: (1..=count).map(|i| [0.01, 0.02, 0.03, i as f32]).collect(),
                max_entries_per_vertex: count,
                touched_vertices: 1,
            });
        }
        let (report, file) = build_with_pages(&input, character, pages)?;
        assert_eq!(report["targetCount"], 130);
        assert_eq!(report["emptyTargets"], json!([]));
        assert!(names.contains(&"tongueOut.001".to_owned()));
        let doc = gltf::Gltf::from_slice(&file)?;
        let root: Value = serde_json::from_slice(&gltf::binary::Glb::from_slice(&file)?.json)?;
        let mesh = doc.meshes().find(|m| m.weights().is_some()).unwrap();
        assert_eq!(
            root["meshes"][mesh.index()]["extras"]["targetNames"],
            json!(names)
        );
        assert_eq!(mesh.weights().unwrap(), &[0.; 130]);
        assert_eq!(
            doc.skins().next().unwrap().joints().count(),
            report["boneCount"].as_u64().unwrap() as usize
        );
        let primitive = mesh.primitives().next().unwrap();
        let reader = primitive.reader(|_| doc.blob.as_deref());
        let mut count = 0;
        for (positions, _, _) in reader.read_morph_targets() {
            assert_eq!(positions.unwrap().next().unwrap(), [0.01, 0.03, -0.02]);
            count += 1;
        }
        assert_eq!(count, 130);
        Ok(())
    }

    #[test]
    fn blink_normals_round_trip_as_glb_endpoint_deltas() -> Result<()> {
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../assets/characters/nren-12_preview.glb");
        use crate::project::{Group, data_path, files, workdir};
        let fixture = workdir()?.join("blink-export.glb");
        fs::create_dir_all(fixture.parent().unwrap())?;
        fs::copy(&input, &fixture)?;
        let morphs = data_path(&fixture, Group::Morphs, files::FACEIT_MORPHS)?;
        fs::copy(
            input.with_file_name("nren-12_preview_faceit_morphs.json"),
            morphs,
        )?;
        // Use the old fixture only as synthetic endpoint input for the writer test.
        let character = loader::load_glb(&fixture)?;
        let (start, map) = loader::head_shell_morph_map(&character).unwrap();
        let shell = loader::welded_head_shell(&character).unwrap().mesh;
        let project = crate::face::sculpt::Project::open(
            &data_path(&fixture, Group::Morphs, files::FACEIT_MORPHS)?,
            shell.positions,
            shell.triangles,
        )?;
        let mut rt = MorphRuntime::build(&project.merged, &map, start, character.vertices.len())?;
        rt.names.insert(0, "neutral".into());
        for e in &mut rt.entries {
            e[3] += 1.;
        }
        let (report, file) = build_with_pages(&fixture, character, vec![rt])?;
        assert!(
            report["targetNames"]
                .as_array()
                .unwrap()
                .iter()
                .all(|n| n != "neutral")
        );
        let glb = gltf::binary::Glb::from_slice(&file)?;
        let json: Value = serde_json::from_slice(&glb.json)?;
        let doc = gltf::Gltf::from_slice(&file)?;
        let mut found = vec![];
        for mesh in doc.meshes() {
            let names = &json["meshes"][mesh.index()]["extras"]["targetNames"];
            for primitive in mesh.primitives() {
                let reader = primitive.reader(|_| doc.blob.as_deref());
                for (slot, (positions, normals, _)) in reader.read_morph_targets().enumerate() {
                    let Some(normals) = normals else { continue };
                    found.push(names[slot].as_str().unwrap());
                    let base = reader.read_normals().unwrap();
                    assert_eq!(base.len(), normals.len());
                    assert_eq!(base.len(), positions.unwrap().len());
                    let mut changed = 0;
                    for (n, d) in base.zip(normals) {
                        let delta = Vec3::from(d);
                        let endpoint = Vec3::from(n) + delta;
                        assert!((endpoint.length() - 1.).abs() < 1e-4);
                        changed += usize::from(delta.length_squared() > 1e-8);
                    }
                    assert!(changed > 0);
                }
            }
        }
        found.sort_unstable();
        assert_eq!(found, ["eyeBlinkLeft", "eyeBlinkRight"]);
        Ok(())
    }
}
