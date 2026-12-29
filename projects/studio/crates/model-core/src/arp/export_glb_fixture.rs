//! 阶段 3.5 GLB 回读夹具：用 `export_verify.json` 的契约与合成形态键页写出 body-only GLB，
//! 用 gltf 独立回读骨名/父子/rest/逆绑定/权重/形态键。

use super::export_fixture::{
    JSON_TOL, VERIFY, assert_vec3, fixture_body, morph_runtime, node_worlds, vec3,
};
use crate::loader::{MeshPart, Vertex};
use anyhow::{Context, Result};
use glam::{Mat3, Mat4, Vec3};
use serde_json::{Value, json};
use std::f32::consts::FRAC_PI_2;

fn check_skin(doc: &gltf::Gltf, raw: &Value, verify: &Value, body: &super::body_export::BodyExport) {
    let skins: Vec<_> = doc.skins().collect();
    assert_eq!(skins.len(), 1);
    let skin = &skins[0];
    assert_eq!(skin.name(), Some(verify["skin_name"].as_str().unwrap()));
    let joints: Vec<_> = skin.joints().collect();
    let want_bones = verify["bones"].as_array().unwrap();
    assert_eq!(joints.len(), want_bones.len());
    assert_eq!(joints.len(), verify["bone_count"].as_u64().unwrap() as usize);
    for (i, (node, want)) in joints.iter().zip(want_bones).enumerate() {
        assert_eq!(node.index(), i, "joints 顺序");
        assert_eq!(node.name(), want["name"].as_str(), "骨名 {i}");
        assert_eq!(raw["nodes"][i]["extras"]["deform"], true);
        let expected_parent = want["parent"].as_str().map(|name| {
            want_bones
                .iter()
                .position(|b| b["name"].as_str() == Some(name))
                .unwrap()
        });
        let got_parent = doc
            .nodes()
            .find(|n| n.children().any(|c| c.index() == i))
            .map(|n| n.index());
        assert_eq!(got_parent, expected_parent, "{} 父级", node.name().unwrap());
    }
    let skeleton = skin.skeleton().context("缺少 skin.skeleton").unwrap();
    assert_eq!(skeleton.name(), Some("root.x"));
    assert_eq!(body.bones.len(), joints.len());
}

fn check_rest(doc: &gltf::Gltf, body: &super::body_export::BodyExport) -> Result<()> {
    let skin = doc.skins().next().context("缺少蒙皮")?;
    let worlds = node_worlds(doc);
    let basis = Mat4::from_rotation_x(-FRAC_PI_2);
    let inverses: Vec<Mat4> = skin
        .reader(|_| doc.blob.as_deref())
        .read_inverse_bind_matrices()
        .context("缺少 inverseBindMatrices")?
        .map(|matrix| Mat4::from_cols_array_2d(&matrix))
        .collect();
    assert_eq!(inverses.len(), body.bones.len());
    let peak = |a: [f32; 16], b: [f32; 16]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0f32, f32::max)
    };
    for (i, bone) in body.bones.iter().enumerate() {
        let expected = basis
            * Mat4::from_translation(bone.head)
            * Mat4::from_mat3(Mat3::from_cols_array_2d(&bone.matrix()));
        let world = peak(expected.to_cols_array(), worlds[i].to_cols_array());
        assert!(world <= 1e-4, "{} rest 世界矩阵差 {world}", bone.name);
        let inverse = peak(expected.inverse().to_cols_array(), inverses[i].to_cols_array());
        assert!(inverse <= 1e-4, "{} inverseBind 差 {inverse}", bone.name);
    }
    Ok(())
}

fn check_attributes(doc: &gltf::Gltf, verify: &Value, body: &super::body_export::BodyExport) -> Result<()> {
    let mesh = doc.meshes().next().context("缺少网格")?;
    let primitive = mesh.primitives().next().context("缺少图元")?;
    let reader = primitive.reader(|_| doc.blob.as_deref());
    let got_joints: Vec<[u16; 4]> = reader
        .read_joints(0)
        .context("缺少 JOINTS_0")?
        .into_u16()
        .collect();
    let got_weights: Vec<[f32; 4]> = reader
        .read_weights(0)
        .context("缺少 WEIGHTS_0")?
        .into_f32()
        .collect();
    assert_eq!(got_joints.len(), body.joints.len());
    assert_eq!(got_weights.len(), body.weights.len());
    let want_joints = verify["joints"].as_array().unwrap();
    let want_weights = verify["weights"].as_array().unwrap();
    for vert in 0..body.joints.len() {
        let json_joints: Vec<u16> = want_joints[vert]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u16)
            .collect();
        assert_eq!(got_joints[vert].as_slice(), json_joints.as_slice(), "GLB 关节 {vert}");
        assert_eq!(got_joints[vert], body.joints[vert], "GLB 关节 {vert}");
        let jw: Vec<f32> = want_weights[vert]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        for slot in 0..4 {
            assert!(
                (got_weights[vert][slot] - jw[slot]).abs() <= JSON_TOL,
                "GLB 权重 {vert}/{slot}"
            );
        }
    }
    Ok(())
}

fn check_morph(doc: &gltf::Gltf, raw: &Value, verify: &Value) -> Result<()> {
    let mesh = doc.meshes().next().context("缺少网格")?;
    let primitive = mesh.primitives().next().context("缺少图元")?;
    let reader = primitive.reader(|_| doc.blob.as_deref());
    let morph = &verify["morph"];
    let names: Vec<&str> = morph["target_names"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(raw["meshes"][0]["extras"]["targetNames"], json!(names));
    assert_eq!(mesh.weights().unwrap(), vec![0.0; names.len()]);
    let targets: Vec<_> = reader.read_morph_targets().collect();
    assert_eq!(targets.len(), names.len());
    for (slot, name) in names.iter().enumerate() {
        let positions = targets[slot].0.as_ref().context("缺少位置位移")?;
        let dims = morph["glb_deltas"][name].as_object().unwrap();
        for (vert_key, expected) in dims {
            let vert: usize = vert_key.parse()?;
            let got = Vec3::from(positions.clone().nth(vert).context("顶点越界")?);
            assert_vec3(&format!("形态键 {name} 顶点 {vert}"), got, vec3(expected), JSON_TOL)?;
        }
        for (vert, delta) in positions.clone().enumerate() {
            if !dims.contains_key(&vert.to_string()) {
                assert_eq!(delta, [0.0, 0.0, 0.0], "形态键 {name} 顶点 {vert} 应为零");
            }
        }
    }
    Ok(())
}

#[test]
fn export_glb_roundtrip_matches_verify_fixture() -> Result<()> {
    let verify: Value = serde_json::from_slice(VERIFY)?;
    let (body, _pipeline, vertices, triangles, _heat) = fixture_body()?;
    let original = json!({
        "asset": {"version": "2.0", "generator": "fixture"},
        "nodes": [{"name": "Body", "mesh": 0}],
        "meshes": [{"name": "Body", "primitives": [{"attributes": {}}]}],
        "accessors": [],
        "bufferViews": [],
        "buffers": [{"byteLength": 0}]
    });
    let glb_vertices: Vec<Vertex> = vertices
        .iter()
        .map(|v| Vertex {
            position: [v.x, v.z, -v.y],
            normal: [0.0, 1.0, 0.0],
            color: [1.0; 4],
            uv: [0.0; 2],
            tex_layer: 0,
            joints: [0; 4],
            weights: [1.0, 0.0, 0.0, 0.0],
            part_id: 1,
            alpha_cutoff: -2.0,
        })
        .collect();
    let part = MeshPart {
        source_node: 0,
        is_body: true,
        node: "Body".into(),
        primitive: 0,
        index_start: 0,
        index_count: triangles.len() * 3,
        vertex_start: 0,
        vertex_count: vertices.len(),
        min: Vec3::ZERO,
        max: Vec3::ZERO,
    };
    let page = morph_runtime(vertices.len());
    let (report, file) = crate::export::write_scene_for_test(
        original,
        vec![part],
        glb_vertices,
        vec![page],
        body.clone(),
        None,
    )?;
    assert_eq!(report["skinName"], verify["skin_name"]);
    assert_eq!(report["arpBoneCount"].as_u64().unwrap() as usize, body.bones.len());
    assert_eq!(report["legacyBoneCount"], 0);
    assert_eq!(report["missingBones"], json!([]));

    let doc = gltf::Gltf::from_slice(&file)?;
    let raw: Value = serde_json::from_slice(&gltf::binary::Glb::from_slice(&file)?.json)?;
    check_skin(&doc, &raw, &verify, &body);
    check_rest(&doc, &body)?;
    check_attributes(&doc, &verify, &body)?;
    check_morph(&doc, &raw, &verify)?;
    Ok(())
}
