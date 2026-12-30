//! Test-only comparison of the reopened Studio package and serialized GLB.
//! 3.5 起身体骨架/蒙皮为 ARP，非身体部件保留旧 SHA 关节引用；不再用旧 SHA 姿态验证。
use super::*;
use crate::face::morph::MORPH_NORMAL_OFFSET;

fn node_worlds(doc: &gltf::Gltf) -> Vec<Mat4> {
    let count = doc.nodes().count();
    let mut local = vec![Mat4::IDENTITY; count];
    let mut parent = vec![None; count];
    for node in doc.nodes() {
        local[node.index()] = Mat4::from_cols_array_2d(&node.transform().matrix());
        for child in node.children() {
            parent[child.index()] = Some(node.index());
        }
    }
    fn resolve(i: usize, local: &[Mat4], parent: &[Option<usize>], out: &mut Vec<Option<Mat4>>) -> Mat4 {
        if let Some(world) = out[i] {
            return world;
        }
        let world = match parent[i] {
            Some(p) => resolve(p, local, parent, out) * local[i],
            None => local[i],
        };
        out[i] = Some(world);
        world
    }
    let mut out = vec![None; count];
    (0..count).for_each(|i| {
        resolve(i, &local, &parent, &mut out);
    });
    out.into_iter().map(Option::unwrap).collect()
}

fn assert_identity(label: &str, matrix: Mat4) -> Result<()> {
    let identity = Mat4::IDENTITY.to_cols_array();
    let got = matrix.to_cols_array();
    let peak = identity
        .iter()
        .zip(got)
        .map(|(a, b)| (a - b).abs())
        .fold(0f32, f32::max);
    ensure!(peak <= 2e-4, "{label} 绑定矩阵偏离单位阵 {peak}");
    Ok(())
}

pub(super) fn roundtrip(
    input: &Path,
    file: &[u8],
    doc: &gltf::Gltf,
    character: &loader::LoadedCharacter,
    pages: &[MorphRuntime],
    names: &[String],
    report: &Value,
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
    let skin = doc.skins().next().context("缺少身体蒙皮")?;
    let joints: Vec<_> = skin.joints().collect();
    let joint_names: Vec<&str> = joints.iter().map(|n| n.name().unwrap_or("?")).collect();
    assert_eq!(joint_names.len(), report["boneCount"].as_u64().unwrap() as usize);
    let arp_count = report["arpBoneCount"].as_u64().unwrap() as usize;
    let inverses: Vec<Mat4> = skin
        .reader(|_| doc.blob.as_deref())
        .read_inverse_bind_matrices()
        .context("缺少逆绑定矩阵")?
        .map(|m| Mat4::from_cols_array_2d(&m))
        .collect();
    assert_eq!(inverses.len(), joints.len());
    let worlds = node_worlds(doc);
    for (i, (node, inverse)) in joints.iter().zip(&inverses).enumerate() {
        assert_eq!(node.index(), i, "skin joints 必须按节点顺序连续");
        assert_identity(&format!("关节 {i} {}", joint_names[i]), worlds[i] * *inverse)?;
    }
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
        let exported_joints: Vec<[u16; 4]> = reader
            .read_joints(0)
            .context("缺少 JOINTS_0")?
            .into_u16()
            .collect();
        let exported_weights: Vec<[f32; 4]> = reader
            .read_weights(0)
            .context("缺少 WEIGHTS_0")?
            .into_f32()
            .collect();
        assert_eq!(exported_joints.len(), vertices.len());
        assert_eq!(exported_weights.len(), vertices.len());
        for (i, (row, weights)) in exported_joints.iter().zip(&exported_weights).enumerate() {
            for &joint in row {
                assert!((joint as usize) < joint_names.len(), "{} 关节越界", part.node);
            }
            if part.is_body {
                let sum: f32 = weights.iter().sum();
                assert!((sum - 1.0).abs() <= 1e-5, "{} 顶点 {i} 权重和 {sum}", part.node);
                assert!(weights.iter().all(|w| w.is_finite() && *w >= 0.0));
                assert!(
                    row.iter().all(|&j| (j as usize) < arp_count),
                    "{} 顶点 {i} 应只引用 ARP 骨",
                    part.node
                );
            } else {
                let source = &vertices[i];
                assert_eq!(weights, &source.weights, "{} 顶点 {i} 权重", part.node);
                for (slot, &old) in source.joints.iter().enumerate() {
                    if weights[slot] == 0.0 {
                        // 零权重槽只是 4 槽填充（可能被重定向到第一根 legacy 关节）。
                        continue;
                    }
                    let name = character
                        .skeleton
                        .bones
                        .get(old as usize)
                        .context("旧关节越界")?
                        .name
                        .as_str();
                    assert_eq!(
                        joint_names[row[slot] as usize], name,
                        "{} 顶点 {i} 槽 {slot} 旧骨名",
                        part.node
                    );
                }
            }
        }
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
        for (i, glb_delta) in from_glb.iter().enumerate() {
            let error = (*glb_delta - from_package[i]).length();
            ensure!(error <= 1e-5, "{} 顶点 {i} 组合位移误差 {error}", part.node);
        }
    }
    ensure!(comparisons > 0, "没有可核对的顶点");
    eprintln!("工程包到 GLB 共比较 {comparisons} 个顶点位移，最大分量误差 {peak}");
    Ok(())
}
