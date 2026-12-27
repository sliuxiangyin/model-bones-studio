//! Test-only comparison of the reopened Studio package and serialized GLB.
use super::*;

pub(super) fn roundtrip(
    input: &Path,
    file: &[u8],
    doc: &gltf::Gltf,
    character: &loader::LoadedCharacter,
    pages: &[MorphRuntime],
    names: &[String],
) -> Result<()> {
    let source = fs::read(input)?;
    let src = gltf::binary::Glb::from_slice(&source)?;
    let dst = gltf::binary::Glb::from_slice(file)?;
    let before: Value = serde_json::from_slice(&src.json)?;
    let after: Value = serde_json::from_slice(&dst.json)?;
    for key in ["materials", "images", "textures", "samplers"] {
        assert_eq!(before[key], after[key], "{key}");
    }
    assert!(
        dst.bin
            .as_deref()
            .unwrap()
            .starts_with(src.bin.as_deref().unwrap())
    );
    let parts: Vec<_> = character
        .parts
        .iter()
        .filter(|p| p.index_count > 0)
        .collect();
    assert_eq!(parts.len(), doc.meshes().count());
    let bind = RigBind::build(&character.skeleton);
    let mut pose = crate::pose::PoseState::rest(bind.bone_count());
    for (name, axis, degrees) in [("chest", 0, 9.), ("neck", 1, -17.), ("head", 2, 13.)] {
        pose.set_axis_rotation(
            bind.bone_index(name).context("缺少姿态测试骨")?,
            axis,
            degrees,
        );
    }
    let studio = crate::pose::compute_joint_matrices(&bind, &pose);
    let skin = doc.skins().next().context("缺少身体蒙皮")?;
    let inverses = skin
        .reader(|_| doc.blob.as_deref())
        .read_inverse_bind_matrices()
        .context("缺少逆绑定矩阵")?;
    let mut world = vec![Mat4::IDENTITY; studio.len()];
    let mut exported = Vec::new();
    for (i, (node, inverse)) in skin.joints().zip(inverses).enumerate() {
        assert_eq!(node.index(), i);
        assert_eq!(bind.bone_index(node.name().unwrap()), Some(i));
        let parent = doc
            .nodes()
            .find(|n| n.children().any(|c| c.index() == i))
            .map(|n| n.index());
        assert_eq!(parent, bind.parent_index[i]);
        let local = Mat4::from_cols_array_2d(&node.transform().matrix());
        world[i] = parent.map_or(Mat4::IDENTITY, |p| world[p])
            * local
            * Mat4::from_quat(pose.rotation_quat(i));
        exported.push(world[i] * Mat4::from_cols_array_2d(&inverse));
    }
    assert_eq!(exported.len(), studio.len());
    let mut posed_peak = 0f32;
    let mut posed_count = 0usize;
    let mut comparisons = 0usize;
    let mut peak = 0f32;
    for (part, mesh) in parts.into_iter().zip(doc.meshes()) {
        let start = part.vertex_start;
        let end = start + part.vertex_count;
        let vertices = &character.vertices[start..end];
        let prim = mesh.primitives().next().unwrap();
        let reader = prim.reader(|_| doc.blob.as_deref());
        assert!(
            reader
                .read_positions()
                .unwrap()
                .eq(vertices.iter().map(|v| v.position)),
            "基础网格 {}",
            part.node
        );
        assert!(
            reader
                .read_joints(0)
                .unwrap()
                .into_u16()
                .eq(vertices.iter().map(|v| v.joints.map(|j| j as u16))),
            "关节 {}",
            part.node
        );
        assert!(
            reader
                .read_weights(0)
                .unwrap()
                .into_f32()
                .eq(vertices.iter().map(|v| v.weights)),
            "蒙皮 {}",
            part.node
        );
        if pages.iter().all(|p| p.offsets[start] == p.offsets[end]) {
            assert_eq!(prim.morph_targets().count(), 0);
            continue;
        }
        assert_eq!(
            after["meshes"][mesh.index()]["extras"]["targetNames"],
            json!(names)
        );
        let mut targets = reader.read_morph_targets();
        let mut from_glb = vec![Vec3::ZERO; vertices.len()];
        let mut from_package = from_glb.clone();
        for page in pages {
            let mut slots = vec![vec![[0f32; 3]; part.vertex_count]; page.names.len()];
            for (local, span) in page.offsets[start..=end].windows(2).enumerate() {
                for &[x, y, z, slot] in &page.entries[span[0] as usize..span[1] as usize] {
                    if slot as usize >= MORPH_NORMAL_OFFSET {
                        continue;
                    }
                    slots[slot as usize][local] = [x, y, z];
                }
            }
            for (name, expected) in page.names.iter().zip(slots).skip(1) {
                let positions = targets.next().context("缺少目标")?.0.context("缺少位移")?;
                assert_eq!(positions.len(), expected.len());
                for (i, ([x, y, z], reference)) in positions.zip(expected).enumerate() {
                    for (a, b) in [x, -z, y].into_iter().zip(reference) {
                        let error = (a - b).abs();
                        ensure!(
                            error <= 1e-5,
                            "{} {name} 顶点 {i} 位移误差 {error}",
                            part.node
                        );
                        peak = peak.max(error);
                    }
                    let weight = 0.5 / (page.names.len() - 1) as f32;
                    from_glb[i] += Vec3::new(x, y, z) * weight;
                    from_package[i] += Vec3::from(reference) * weight;
                    comparisons += 1;
                }
            }
        }
        assert!(targets.next().is_none());
        for (i, vertex) in vertices.iter().enumerate() {
            let [x, y, z] = vertex.position;
            let a = Vec3::new(x, y, z) + from_glb[i];
            let b = Vec3::new(x, -z, y) + from_package[i];
            let mut actual = Vec3::ZERO;
            let mut expected = Vec3::ZERO;
            for (j, w) in vertex.joints.into_iter().zip(vertex.weights) {
                if w == 0. {
                    continue;
                }
                actual += exported[j as usize].transform_point3(a) * w;
                expected += studio[j as usize].transform_point3(b) * w;
            }
            let err = (Vec3::new(actual.x, -actual.z, actual.y) - expected).length();
            ensure!(err <= 1e-5, "{} 组合姿态顶点 {i} 误差 {err}", part.node);
            posed_peak = posed_peak.max(err);
            posed_count +=
                usize::from(from_glb[i].length_squared() > 0. && actual.distance(a) > 1e-5);
        }
    }
    ensure!(posed_count > 0, "没有同时受表情与姿态影响的顶点");
    eprintln!("姿态叠加 {posed_count} 个双重影响顶点，最大距离误差 {posed_peak}");
    ensure!(comparisons > 0, "没有可核对的顶点");
    eprintln!("工程包到 GLB 共比较 {comparisons} 个顶点位移，最大分量误差 {peak}");
    Ok(())
}
