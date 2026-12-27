use super::*;
use crate::skeleton::{RigStatus, SkeletonBone};
use glam::{Mat3, Quat, Vec3};
use serde_json::{Value, json};

fn fixture(
    edit: impl FnOnce(&mut Value, &mut Vec<u8>),
) -> (gltf::Gltf, DraftSkeleton, BodyMesh, Vec<MeshPart>) {
    let bone = |name: &str, parent: Option<&str>, head: Vec3| SkeletonBone {
        name: name.into(),
        parent: parent.map(String::from),
        head,
        tail: head + Vec3::Y,
        axes: Mat3::IDENTITY,
        deform: parent.is_some(),
    };
    let skeleton = DraftSkeleton {
        status: RigStatus::Draft,
        character_height: 2.,
        bones: vec![
            bone("root", None, Vec3::ZERO),
            bone("pelvis", Some("root"), Vec3::Z),
            bone("spine", Some("pelvis"), Vec3::Z * 2.),
        ],
    };
    let rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    let mut bin = Vec::new();
    for i in [2, 0, 1] {
        let inverse =
            (Mat4::from_quat(rotation) * Mat4::from_translation(skeleton.bones[i].head)).inverse();
        bin.extend_from_slice(bytemuck::bytes_of(&inverse.to_cols_array()));
    }
    bin.extend_from_slice(&[0u8; 36]);
    bin.extend_from_slice(&[0, 2, 1, 0].repeat(3));
    bin.extend_from_slice(&[51, 204, 0, 0].repeat(3));
    bin.extend_from_slice(&[255, 0, 0, 0].repeat(3));
    bin.extend_from_slice(&[0, 0, 255, 0].repeat(3));
    let primitive = |w| json!({"attributes":{"POSITION":1,"JOINTS_0":2,"WEIGHTS_0":w}});
    let mut doc = json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,3]}],
        "nodes":[{"name":"root","rotation":rotation.to_array(),"children":[1]},
            {"name":"pelvis","translation":[0,0,1],"children":[2]},
            {"name":"spine","translation":[0,0,1]}, {"mesh":0,"skin":0}],
        "skins":[{"joints":[2,0,1],"skeleton":0,"inverseBindMatrices":0}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteLength":bin.len()}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"MAT4"},
            {"bufferView":0,"byteOffset":192,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[0,0,0]},
            {"bufferView":0,"byteOffset":228,"componentType":5121,"count":3,"type":"VEC4"},
            {"bufferView":0,"byteOffset":240,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"},
            {"bufferView":0,"byteOffset":252,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"},
            {"bufferView":0,"byteOffset":264,"componentType":5121,"normalized":true,"count":3,"type":"VEC4"}],
        "meshes":[{"primitives":[primitive(3),primitive(5),primitive(4)]}]
    });
    edit(&mut doc, &mut bin);
    let mut file = gltf::Gltf::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
    file.blob = Some(bin);
    let mesh = BodyMesh {
        positions: vec![Vec3::ZERO; 6],
        triangles: vec![],
    };
    let parts = (0..3)
        .map(|i| MeshPart {
            source_node: 3,
            is_body: i != 1,
            node: "body".into(),
            primitive: i,
            index_start: i * 3,
            index_count: 3,
            vertex_start: i * 3,
            vertex_count: 3,
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        })
        .collect();
    (file, skeleton, mesh, parts)
}

#[test]
fn remaps_skin_order_and_skips_attachment_in_body() {
    let (file, skeleton, mesh, parts) = fixture(|_, _| {});
    let weights = read(&file, &mesh, &skeleton, &parts).unwrap();
    assert_eq!(weights.palette, ["pelvis", "spine"]);
    assert_eq!(weights.per_vertex[0].map(|i| i.bone), [0, 1, 0, 0]);
    for (influence, expected) in weights.per_vertex[0].iter().zip([0.8, 0.2, 0., 0.]) {
        assert!((influence.weight - expected).abs() < 1e-6);
    }
    assert_eq!(weights.per_vertex[3].map(|i| i.bone), [1, 0, 0, 0]);
    let mut vertices = vec![super::super::Vertex::bound_to_root(2); 9];
    restore_parts(&file, &skeleton, &parts, &mut vertices).unwrap();
    assert_eq!(vertices[3].joints, [0; 4]);
    assert_eq!(vertices[3].weights, [1., 0., 0., 0.]);
    assert_eq!(vertices[0].joints[0], 2);
}

fn rejects(edit: impl FnOnce(&mut Value, &mut Vec<u8>), message: &str) {
    let (file, skeleton, mesh, parts) = fixture(edit);
    let err = read(&file, &mesh, &skeleton, &parts)
        .err()
        .expect("invalid binding accepted");
    assert!(err.to_string().contains(message), "{err:#}");
}

#[test]
fn rejects_incompatible_bind_and_ambiguous_names() {
    rejects(|_, b| b[..4].fill(0), "逆绑定");
    rejects(|d, _| d["nodes"][1]["name"] = json!("spine"), "重复");
    rejects(
        |d, _| d["nodes"][1]["translation"] = json!([0, 0, 2]),
        "静止",
    );
    rejects(
        |d, _| {
            d["skins"][0]
                .as_object_mut()
                .unwrap()
                .remove("inverseBindMatrices")
                .map(drop)
                .unwrap()
        },
        "缺少",
    );
}

#[test]
fn preserves_exporter_float_weights_and_u16_joints() {
    let (file, skeleton, mesh, parts) = fixture(|doc, bin| {
        doc["accessors"][2]["componentType"] = json!(5123);
        doc["accessors"][2]["byteOffset"] = json!(bin.len());
        bin.extend_from_slice(bytemuck::cast_slice(&[0u16, 2, 0, 0].repeat(3)));
        doc["accessors"][3]["componentType"] = json!(5126);
        doc["accessors"][3]["normalized"] = json!(false);
        doc["accessors"][3]["byteOffset"] = json!(bin.len());
        bin.extend_from_slice(bytemuck::cast_slice(&[0.625f32, 0.375, 0., 0.].repeat(3)));
        doc["buffers"][0]["byteLength"] = json!(bin.len());
        doc["bufferViews"][0]["byteLength"] = json!(bin.len());
    });
    let weights = read(&file, &mesh, &skeleton, &parts).unwrap();
    assert_eq!(
        weights.per_vertex[0].map(|i| i.weight),
        [0.625, 0.375, 0., 0.]
    );
    assert_eq!(weights.per_vertex[0].map(|i| i.bone), [1, 0, 0, 0]);
}

#[test]
fn rejects_lossy_weight_conversion() {
    rejects(|_, b| b[228] = 3, "越界");
    rejects(|_, b| b[228] = 1, "非变形");
    rejects(|_, b| b[240] = 0, "权重和");
    rejects(
        |d, _| d["meshes"][0]["primitives"][0]["attributes"]["JOINTS_1"] = json!(2),
        "无损",
    );
}

#[test]
fn accepts_custom_vertex_attribute_semantics() {
    let (file, skeleton, mesh, parts) = fixture(|d, _| {
        let attributes = d["meshes"][0]["primitives"][0]["attributes"]
            .as_object_mut()
            .unwrap();
        attributes.insert("_OCCLUSION".into(), json!(1));
        attributes.insert("_STRAIN".into(), json!(1));
    });
    let weights = read(&file, &mesh, &skeleton, &parts).unwrap();
    assert_eq!(weights.palette, ["pelvis", "spine"]);
}

#[test]
fn late_attachment_error_leaves_all_vertices_untouched() {
    let (file, skeleton, _, mut parts) = fixture(|_, _| {});
    parts[2].is_body = false;
    let mut vertices = vec![super::super::Vertex::bound_to_root(2); 8];
    let before = vertices.clone();
    let err = restore_parts(&file, &skeleton, &parts, &mut vertices).unwrap_err();
    assert!(err.to_string().contains("范围"));
    assert_eq!(
        bytemuck::cast_slice::<_, u8>(&vertices),
        bytemuck::cast_slice::<_, u8>(&before)
    );
}

fn full_rig() -> (gltf::Gltf, DraftSkeleton) {
    use crate::config::BoneName;
    let (file, draft, _, _) = fixture(|d, _| {
        let all = BoneName::ALL;
        let mut nodes = vec![];
        for name in all {
            let children: Vec<_> = all
                .iter()
                .enumerate()
                .filter(|(_, n)| n.parent() == Some(name))
                .map(|(i, _)| i)
                .collect();
            let mut node =
                json!({"name":name.as_str(),"children":children,"translation":[0,0,0.125]});
            if name == BoneName::Root {
                node["rotation"] =
                    json!(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2).to_array());
                node["translation"] = json!([1, 2, 3]);
            }
            nodes.push(node);
        }
        nodes.push(json!({"mesh":0,"skin":0}));
        d["nodes"] = json!(nodes);
        d["scenes"][0]["nodes"] = json!([0, all.len()]);
        d["skins"][0]["joints"] = json!((0..all.len()).rev().collect::<Vec<_>>());
    });
    (file, draft)
}

#[test]
fn source_pose_recovers_fingers_without_landmarks_or_sidecars() {
    use crate::config::BoneName;
    let (file, draft) = full_rig();
    let rig = source_rig(&file, &draft).unwrap();
    assert_eq!(rig.bones.len(), BoneName::ALL.len());
    assert_eq!(rig.bones[0].name, BoneName::Root.as_str());
    assert!(rig.bones[0].head.abs_diff_eq(Vec3::new(1., -3., 2.), 1e-5));
    let pelvis = rig.bone(BoneName::Pelvis.as_str()).unwrap();
    assert!(pelvis.head.abs_diff_eq(Vec3::new(1., -3., 2.125), 1e-5));
    let finger = rig.bone(BoneName::Thumb01L.as_str()).unwrap();
    assert!(finger.axes.abs_diff_eq(Mat3::IDENTITY, 1e-5));
    assert!(finger.deform && finger.tail.distance(finger.head) > 0.);
    assert_eq!(finger.parent.as_deref(), Some(BoneName::HandL.as_str()));
    assert!(!rig.bone(BoneName::EyeL.as_str()).unwrap().deform);
}
