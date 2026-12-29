//! 3.6 头部联合测试：旧 SHA `head` 子树挂接到 ARP `head.x`，rest 世界矩阵不变；
//! 身体头壳与脸/眼/牙/舌非身体部件只引用各自骨集；对 `head.x` 施加旋转时两者都
//! 按一次旋转跟随，且无重复变形。

use super::write_scene_for_test;
use crate::arp::body_export::{BodyBone, BodyExport};
use crate::loader::{MeshPart, Vertex};
use crate::skeleton::{DraftSkeleton, RigStatus, SkeletonBone};
use anyhow::{Context, Result};
use glam::{Mat3, Mat4, Vec3};
use serde_json::{Value, json};
use std::f32::consts::FRAC_PI_2;

const OLD_BONES: [(&str, Option<&str>, [f32; 3]); 12] = [
    ("root", None, [0.0, 0.0, 0.0]),
    ("pelvis", Some("root"), [0.0, 0.0, 0.9]),
    ("spine_01", Some("pelvis"), [0.0, 0.0, 1.0]),
    ("spine_02", Some("spine_01"), [0.0, 0.0, 1.15]),
    ("chest", Some("spine_02"), [0.0, 0.0, 1.3]),
    ("neck", Some("chest"), [0.0, 0.0, 1.45]),
    ("head", Some("neck"), [0.0, 0.0, 1.55]),
    ("jaw", Some("head"), [0.0, 0.0, 1.5]),
    ("eye_l", Some("head"), [0.03, 0.0, 1.62]),
    ("eye_r", Some("head"), [-0.03, 0.0, 1.62]),
    ("brow_l", Some("head"), [0.03, 0.0, 1.68]),
    ("lid_upper_l", Some("head"), [0.03, 0.0, 1.66]),
];

fn old_skeleton() -> DraftSkeleton {
    let axes = Mat3::from_rotation_z(0.25);
    DraftSkeleton {
        status: RigStatus::Draft,
        character_height: 1.8,
        bones: OLD_BONES
            .iter()
            .map(|(name, parent, head)| SkeletonBone {
                name: (*name).to_string(),
                parent: parent.map(str::to_string),
                head: Vec3::from_array(*head),
                tail: Vec3::from_array(*head) + Vec3::Y * 0.1,
                deform: true,
                axes,
            })
            .collect(),
    }
}

fn old_index(name: &str) -> usize {
    OLD_BONES.iter().position(|(n, _, _)| *n == name).unwrap()
}

fn arp_bodies(with_head: bool) -> BodyExport {
    let raw: Vec<(&str, Option<usize>, [f32; 3], [f32; 3])> = if with_head {
        vec![
            ("root.x", None, [0.0, 0.0, 0.0], [0.0, 0.0, 0.2]),
            ("spine_01.x", Some(0), [0.0, 0.0, 0.9], [0.0, 0.0, 1.3]),
            ("neck.x", Some(1), [0.0, 0.0, 1.4], [0.0, 0.0, 1.55]),
            ("head.x", Some(2), [0.0, 0.0, 1.55], [0.0, 0.0, 1.75]),
        ]
    } else {
        vec![
            ("root.x", None, [0.0, 0.0, 0.0], [0.0, 0.0, 0.2]),
            ("neck.x", Some(0), [0.0, 0.0, 1.4], [0.0, 0.0, 1.55]),
        ]
    };
    let bones: Vec<BodyBone> = raw
        .iter()
        .map(|(name, parent, head, tail)| BodyBone {
            name: (*name).to_string(),
            parent: *parent,
            head: Vec3::from_array(*head),
            tail: Vec3::from_array(*tail),
            roll: 0.1,
        })
        .collect();
    let joints: Vec<[u16; 4]> = if with_head {
        vec![
            [3, 0, 0, 0],       // 头壳：仅 ARP head.x
            [2, 0, 0, 0],       // 颈部：仅 ARP neck.x
            [3, 2, 0, 0],       // 头颈混合
        ]
    } else {
        vec![[0, 0, 0, 0], [1, 0, 0, 0], [1, 0, 0, 0]]
    };
    let weights: Vec<[f32; 4]> = if with_head {
        vec![[1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.6, 0.4, 0.0, 0.0]]
    } else {
        vec![[1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0]]
    };
    BodyExport { bones, joints, weights, missing: Vec::new() }
}

fn vertex(position: [f32; 3], joints: [u32; 4], weights: [f32; 4]) -> Vertex {
    Vertex {
        position,
        normal: [0.0, 1.0, 0.0],
        color: [1.0; 4],
        uv: [0.0; 2],
        tex_layer: 0,
        joints,
        weights,
        part_id: 1,
        alpha_cutoff: -2.0,
    }
}

/// 合成场景：身体 3 顶点 + 面部(head 0.75 / jaw 0.25)、双眼、上下牙、舌 6 个非身体部件。
fn scene() -> (Value, Vec<MeshPart>, Vec<Vertex>, Vec<Vertex>) {
    let body = vec![
        vertex([0.05, 0.02, 1.6], [3, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        vertex([0.01, 0.0, 1.48], [2, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        vertex([0.02, 0.01, 1.52], [3, 2, 0, 0], [0.6, 0.4, 0.0, 0.0]),
    ];
    let parts_spec: Vec<(&str, bool, [f32; 3], [u32; 4], [f32; 4])> = vec![
        ("Body", true, [0.05, 0.02, 1.6], [3, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        ("Face", false, [0.04, 0.02, 1.58], [old_index("head") as u32, old_index("jaw") as u32, 0, 0], [0.75, 0.25, 0.0, 0.0]),
        ("EyeL", false, [0.03, 0.01, 1.62], [old_index("eye_l") as u32, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        ("EyeR", false, [-0.03, 0.01, 1.62], [old_index("eye_r") as u32, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        ("UpperTeeth", false, [0.0, 0.03, 1.52], [old_index("head") as u32, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        ("LowerTeeth", false, [0.0, 0.03, 1.49], [old_index("jaw") as u32, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
        ("Tongue", false, [0.0, 0.01, 1.47], [old_index("jaw") as u32, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
    ];
    let mut vertices = body.clone();
    let mut parts = Vec::new();
    for (i, (name, is_body, position, joints, weights)) in parts_spec.into_iter().enumerate() {
        let start = if i == 0 { 0 } else { vertices.len() };
        let count = if i == 0 { body.len() } else { 1 };
        if i > 0 {
            vertices.push(vertex(position, joints, weights));
        }
        parts.push(MeshPart {
            source_node: i,
            is_body,
            node: name.into(),
            primitive: 0,
            index_start: i * 3,
            index_count: 3,
            vertex_start: start,
            vertex_count: count,
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        });
    }
    let nodes: Vec<Value> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| json!({"name": p.node, "mesh": i}))
        .collect();
    let meshes: Vec<Value> = parts
        .iter()
        .map(|p| json!({"name": p.node, "primitives": [{"attributes": {}}]}))
        .collect();
    let original = json!({
        "asset": {"version": "2.0", "generator": "head-joint-test"},
        "nodes": nodes,
        "meshes": meshes,
        "accessors": [],
        "bufferViews": [],
        "buffers": [{"byteLength": 0}]
    });
    (original, parts, vertices, body)
}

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
    for i in 0..count {
        resolve(i, &local, &parent, &mut out);
    }
    out.into_iter().flatten().collect()
}

fn descendants(doc: &gltf::Gltf, root: usize) -> Vec<bool> {
    let mut under = vec![false; doc.nodes().count()];
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        under[i] = true;
        let node = doc.nodes().nth(i).unwrap();
        stack.extend(node.children().map(|c| c.index()));
    }
    under
}

#[test]
fn head_x_parents_legacy_head_and_follows_once() -> Result<()> {
    let skeleton = old_skeleton();
    let (original, parts, vertices, _body_vertices) = scene();
    let (report, file) = write_scene_for_test(
        original,
        parts.clone(),
        vertices.clone(),
        Vec::new(),
        arp_bodies(true),
        Some(std::sync::Arc::new(skeleton)),
    )?;
    assert_eq!(report["arpBoneCount"], 4);
    assert_eq!(report["legacyBoneCount"], 4);
    assert_eq!(report["boneCount"], 8);
    let doc = gltf::Gltf::from_slice(&file)?;
    let skin = doc.skins().next().context("缺少皮肤")?;
    let joints: Vec<_> = skin.joints().collect();
    let names: Vec<&str> = joints.iter().map(|n| n.name().unwrap()).collect();
    let index = |name: &str| names.iter().position(|n| *n == name);
    for gone in ["root", "pelvis", "spine_01", "spine_02", "chest", "neck"] {
        assert!(index(gone).is_none(), "旧骨 {gone} 不应进入头部闭包: {names:?}");
    }
    for kept in ["head", "jaw", "eye_l", "eye_r"] {
        assert!(index(kept).is_some(), "缺少旧骨 {kept}: {names:?}");
    }
    let head_x = index("head.x").context("缺少 head.x")?;
    let head = index("head").context("缺少 head")?;
    let head_node = doc.nodes().nth(head).unwrap();
    let parent = doc
        .nodes()
        .find(|n| n.children().any(|c| c.index() == head))
        .map(|n| n.index());
    assert_eq!(parent, Some(head_x), "旧 head 的父级应为 head.x");
    assert_eq!(head_node.name(), Some("head"));
    assert_eq!(skin.skeleton().map(|n| n.name().unwrap_or("")), Some("root.x"));

    let worlds = node_worlds(&doc);
    let basis = Mat4::from_rotation_x(-FRAC_PI_2);
    let axes = Mat3::from_rotation_z(0.25);
    let expected_head = basis
        * Mat4::from_translation(Vec3::from_array(OLD_BONES[old_index("head")].2))
        * Mat4::from_mat3(axes);
    let peak = |a: Mat4, b: Mat4| {
        a.to_cols_array()
            .iter()
            .zip(b.to_cols_array())
            .map(|(x, y)| (x - y).abs())
            .fold(0f32, f32::max)
    };
    assert!(peak(worlds[head], expected_head) <= 1e-4, "旧 head rest 世界矩阵应保持不变");
    let inverses: Vec<Mat4> = skin
        .reader(|_| doc.blob.as_deref())
        .read_inverse_bind_matrices()
        .context("缺少逆绑定")?
        .map(|m| Mat4::from_cols_array_2d(&m))
        .collect();
    assert!(peak(inverses[head], expected_head.inverse()) <= 1e-4);

    // 每个部件的关节引用与权重保持契约：身体仅 ARP，非身体仅 legacy 且权重不变。
    let mut rotations = Vec::new();
    for (part_index, part) in parts.iter().enumerate() {
        let mesh = doc.meshes().nth(part_index).unwrap();
        let prim = mesh.primitives().next().unwrap();
        let reader = prim.reader(|_| doc.blob.as_deref());
        let positions: Vec<Vec3> = reader
            .read_positions()
            .unwrap()
            .map(Vec3::from)
            .collect();
        let rows: Vec<[u16; 4]> = reader.read_joints(0).unwrap().into_u16().collect();
        let weights: Vec<[f32; 4]> = reader.read_weights(0).unwrap().into_f32().collect();
        for row in &rows {
            if part.is_body {
                assert!(
                    row.iter().all(|&j| (j as usize) < report["arpBoneCount"].as_u64().unwrap() as usize),
                    "{} 应只引用 ARP 骨: {row:?}",
                    part.node
                );
            } else {
                assert!(
                    row.iter().all(|&j| (j as usize) >= report["arpBoneCount"].as_u64().unwrap() as usize),
                    "{} 应只引用 legacy 骨: {row:?}",
                    part.node
                );
            }
        }
        let source = &vertices[part.vertex_start..part.vertex_start + part.vertex_count];
        if !part.is_body {
            for (i, (row, weight)) in rows.iter().zip(&weights).enumerate() {
                assert_eq!(weight, &source[i].weights, "{} 顶点 {i} 权重应保持不变", part.node);
                for (slot, &old) in source[i].joints.iter().enumerate() {
                    if source[i].weights[slot] == 0.0 {
                        continue;
                    }
                    let old_name = OLD_BONES[old as usize].0;
                    assert_eq!(names[row[slot] as usize], old_name, "{} 顶点 {i} 槽 {slot}", part.node);
                }
            }
        }
        rotations.push((positions, rows, weights));
    }

    // 对 ARP head.x 绕其骨头施加一次旋转：所有 head 子树的关节按同一变换跟随。
    let pivot = worlds[head_x].transform_point3(Vec3::ZERO);
    let rotate = Mat4::from_translation(pivot)
        * Mat4::from_rotation_y(0.7)
        * Mat4::from_translation(-pivot);
    let under = descendants(&doc, head_x);
    let posed: Vec<Mat4> = worlds
        .iter()
        .enumerate()
        .map(|(i, w)| if under[i] { rotate * *w } else { *w })
        .collect();
    let joint_matrices: Vec<Mat4> = posed
        .iter()
        .zip(&inverses)
        .map(|(w, inv)| *w * *inv)
        .collect();
    let skin_point = |row: &[u16; 4], weights: &[f32; 4], v: Vec3| -> Vec3 {
        let mut out = Vec3::ZERO;
        for slot in 0..4 {
            let w = weights[slot];
            if w != 0.0 {
                out += joint_matrices[row[slot] as usize].transform_point3(v) * w;
            }
        }
        out
    };
    let near = |a: Vec3, b: Vec3, label: &str| {
        let d = (a - b).length();
        assert!(d <= 1e-4, "{label} 偏差 {d}: got {a:?} want {b:?}");
    };

    // 身体头壳纯 head.x、头颈混合、纯 neck.x。
    let (body_pos, body_rows, body_weights) = &rotations[0];
    near(skin_point(&body_rows[0], &body_weights[0], body_pos[0]), rotate.transform_point3(body_pos[0]), "身体头壳");
    let double = rotate * rotate;
    assert!(
        (rotate.transform_point3(body_pos[0]) - double.transform_point3(body_pos[0])).length() > 1e-3,
        "测试姿态下二次旋转应与单次可区分"
    );
    near(skin_point(&body_rows[1], &body_weights[1], body_pos[1]), body_pos[1], "身体颈部不应随 head.x");
    let blend = rotate.transform_point3(body_pos[2]) * 0.6 + body_pos[2] * 0.4;
    near(skin_point(&body_rows[2], &body_weights[2], body_pos[2]), blend, "身体头颈混合");

    // 脸/眼/牙/舌（legacy 骨，全在 head.x 子树）都只跟随一次旋转。
    for (part_index, label) in [(1, "脸"), (2, "左眼"), (3, "右眼"), (4, "上牙"), (5, "下牙"), (6, "舌")] {
        let (pos, rows, weights) = &rotations[part_index];
        let want = rotate.transform_point3(pos[0]);
        near(skin_point(&rows[0], &weights[0], pos[0]), want, label);
        assert!(
            (want - double.transform_point3(pos[0])).length() > 1e-3,
            "{label} 不应重复旋转"
        );
    }
    Ok(())
}

#[test]
fn missing_head_x_is_an_error() {
    let (original, parts, vertices, _) = scene();
    let error = write_scene_for_test(
        original,
        parts,
        vertices,
        Vec::new(),
        arp_bodies(false),
        Some(std::sync::Arc::new(old_skeleton())),
    )
    .expect_err("缺少 head.x 时必须报错");
    let message = format!("{error:#}");
    assert!(message.contains("head.x"), "{message}");
    assert!(message.contains("挂接头部"), "{message}");
}
