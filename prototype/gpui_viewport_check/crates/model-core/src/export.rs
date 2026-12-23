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
    ensure!(!output.try_exists()?, "输出文件已存在，请指定新路径");
    let (report, file) = build_glb(input)?;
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
    let sidecar = crate::project::data_path(
        input,
        crate::project::Group::Morphs,
        crate::project::files::FACEIT_MORPHS,
    )?;
    let morph = if sidecar.try_exists()? {
        let (start, map) =
            loader::head_shell_morph_map(&character).context("无法定位形态键头壳")?;
        let mesh = loader::welded_head_shell(&character)
            .context("缺少形态键网格")?
            .mesh;
        let project = crate::face::sculpt::Project::open(&sidecar, mesh.positions, mesh.triangles)?;
        let mut rt = MorphRuntime::build(&project.merged, &map, start, character.vertices.len())?;
        use crate::face::sculpt::eyelid::Lashes;
        Lashes::extend(&mut rt, &project, &Lashes::bind(&character, &project));
        // Standard glTF targets store the endpoint only, without in-between corrections.
        let head = character
            .parts
            .iter()
            .find(|part| part.vertex_start == start && part.vertex_count == map.len())
            .context("缺少头壳图元")?;
        rt.add_blink_normals(
            &character.vertices[start..start + map.len()],
            &character.indices[head.index_start..head.index_start + head.index_count],
            start,
        );
        Some((start, rt))
    } else {
        None
    };
    let mut meshes = Vec::new();
    let mut empty = Vec::new();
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
        let eye = character.classifications.iter().any(|c| {
            c.kind.is_eye()
                && c.node == part.node
                && c.primitive == part.primitive
        });
        if let Some((_, runtime)) = morph.as_ref().filter(|(start, rt)| {
            eye || *start == part.vertex_start
                || rt.offsets[part.vertex_start]
                    != rt.offsets[part.vertex_start + part.vertex_count]
        }) {
            let mut targets = Vec::new();
            for (slot, name) in runtime.names.iter().enumerate() {
                let mut deltas = vec![[0.0; 3]; vertices.len()];
                let mut normals = None;
                // glTF has no portable weight-to-joint driver. Bake only the endpoint here.
                if eye {
                    for (bone, rot) in crate::pose::gaze(&bind, std::slice::from_ref(name), &[1.]) {
                        for (v, delta) in vertices.iter().zip(&mut deltas) {
                            let [x, z, ny] = v.position;
                            let a = Vec3::new(x, -ny, z);
                            let w: f32 = v
                                .joints
                                .iter()
                                .zip(v.weights)
                                .filter(|(j, _)| **j as usize == bone)
                                .map(|(_, w)| w)
                                .sum();
                            let d = (rot.transform_point3(a) - a) * w;
                            *delta = [d.x, d.z, -d.y];
                        }
                    }
                }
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
                if part.vertex_start == morph.as_ref().unwrap().0
                    && deltas.iter().all(|v| *v == [0.0; 3])
                {
                    empty.push(name);
                }
                let mut target = json!({"POSITION":buffers.positions(&deltas)});
                if let Some(values) = normals {
                    target["NORMAL"] = json!(buffers.accessor(&values, 5126, "VEC3"));
                }
                targets.push(target);
            }
            primitive["targets"] = json!(targets);
            mesh["extras"] = json!({"targetNames":runtime.names});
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
    let names = morph
        .as_ref()
        .map(|(_, m)| m.names.as_slice())
        .unwrap_or_default();
    let report = json!({"boneCount":bones.len(),"missingBones":missing,"targetCount":names.len(),"emptyTargets":empty,"pendingParts":pending,"status":if missing.is_empty() && names.len()==52 && empty.is_empty() && pending.is_empty() {"complete"}else{"draft"}});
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
mod tests {
    use super::*;

    #[test]
    fn blink_normals_round_trip_as_glb_endpoint_deltas() -> Result<()> {
        let input = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../assets/characters/nren-12_preview.glb");
        use crate::project::{Group, data_path, files, workdir};
        let fixture = workdir()?.join("blink-export.glb");
        fs::create_dir_all(fixture.parent().unwrap())?;
        fs::copy(&input, &fixture)?;
        let morphs = data_path(&fixture, Group::Morphs, files::FACEIT_MORPHS)?;
        fs::copy(input.with_file_name("nren-12_preview_faceit_morphs.json"), morphs)?;
        let (_, file) = build_glb(&fixture)?;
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
