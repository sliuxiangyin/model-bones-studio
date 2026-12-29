//! 阶段 3.5 导出契约夹具对照：`assets/arp/export_verify.json`（来源：Blender 夹具
//! `pipeline_fixture.json pipe_default` 的 ARP 变形骨 rest + `bind_heat_fixture.json
//! `heat_improve` 的 HEAT 权重 top4 归一化 + 合成形态键页）与实际 GLB 回读逐项核对。

use super::body_export::{BodyExport, BodyExportOptions, SKIN_NAME, bind_body_export};
use crate::face::morph::MorphRuntime;
use anyhow::{Context, Result, ensure};
use glam::{Mat3, Mat4, Vec3};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) const VERIFY: &[u8] = include_bytes!("../../../../../../assets/arp/export_verify.json");
const PIPELINE_FIXTURE: &[u8] =
    include_bytes!("../../../../../../assets/arp/pipeline_fixture.json");
const HEAT_FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/bind_heat_fixture.json");
const POS_TOL: f32 = 2.5e-4;
const AXIS_TOL: f32 = 6e-4;
const ROLL_TOL: f32 = 1.2e-3;
pub(super) const JSON_TOL: f32 = 2e-5;
const WEIGHT_TOL: f32 = 1e-5;

pub(super) fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

fn fixture_case(root: &[u8], nested_settings: bool, id: &str) -> Value {
    let json: Value = serde_json::from_slice(root).expect("夹具 JSON");
    json["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| {
            if nested_settings {
                case["settings"]["id"].as_str() == Some(id)
            } else {
                case["id"].as_str() == Some(id)
            }
        })
        .unwrap_or_else(|| panic!("缺少夹具用例 {id}"))
        .clone()
}

fn mesh_of(case: &Value) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let vertices = case["mesh"]["vertices"]
        .as_array()
        .expect("vertices")
        .iter()
        .map(vec3)
        .collect();
    let triangles = case["mesh"]["triangles"]
        .as_array()
        .expect("triangles")
        .iter()
        .map(|t| {
            let ids = t.as_array().unwrap();
            [0, 1, 2].map(|i| ids[i].as_u64().unwrap() as u32)
        })
        .collect();
    (vertices, triangles)
}

pub(super) fn fixture_body() -> Result<(BodyExport, Value, Vec<Vec3>, Vec<[u32; 3]>, Value)> {
    let pipeline = fixture_case(PIPELINE_FIXTURE, true, "pipe_default");
    let heat = fixture_case(HEAT_FIXTURE, false, "heat_improve");
    let (vertices, triangles) = mesh_of(&heat);
    let mut rig = super::pipeline_fixture::build_case_rig(&pipeline);
    let rig_scale = pipeline["rig_scale"].as_f64().unwrap() as f32;
    let body = bind_body_export(
        &mut rig,
        rig_scale,
        &vertices,
        &triangles,
        BodyExportOptions::default(),
    )?;
    Ok((body, pipeline, vertices, triangles, heat))
}

fn morph_names() -> Vec<String> {
    ["jawOpen", "eyeBlinkLeft"].map(String::from).to_vec()
}

pub(super) fn morph_runtime(vertex_count: usize) -> MorphRuntime {
    let mut offsets = vec![2u32; vertex_count + 1];
    offsets[0] = 0;
    offsets[1] = 1;
    MorphRuntime {
        names: std::iter::once("neutral".into())
            .chain(morph_names())
            .collect(),
        offsets,
        entries: vec![[0.01, 0.02, 0.03, 1.0], [0.04, -0.02, 0.01, 2.0]],
        max_entries_per_vertex: 1,
        touched_vertices: 2,
    }
}

fn verify_value(body: &BodyExport, rig_scale: f32, vertex_count: usize) -> Value {
    let bones: Vec<Value> = body
        .bones
        .iter()
        .map(|bone| {
            let matrix = super::math::vec_roll_to_mat3(bone.tail - bone.head, bone.roll);
            let x_axis = super::math::mat3_col(&matrix, 0);
            let z_axis = super::math::mat3_col(&matrix, 2);
            json!({
                "name": bone.name,
                "parent": bone.parent.map(|p| body.bones[p].name.clone()),
                "head": bone.head.to_array(),
                "tail": bone.tail.to_array(),
                "roll": bone.roll,
                "x_axis": x_axis.to_array(),
                "z_axis": z_axis.to_array(),
            })
        })
        .collect();
    json!({
        "source": {
            "note": "阶段 3.5 导出契约期望值：由 Blender 夹具 pipeline_fixture(pipe_default) 变形骨 rest 与 bind_heat_fixture(heat_improve) HEAT 权重 top4 归一化经 Studio ARP 导出契约计算；形态键为合成页。",
            "pipeline_fixture": "pipeline_fixture.json pipe_default",
            "bind_heat_fixture": "bind_heat_fixture.json heat_improve",
            "rig_scale": rig_scale,
            "body_vertices": vertex_count,
        },
        "skin_name": SKIN_NAME,
        "bone_count": body.bones.len(),
        "bones": bones,
        "vertex_count": body.joints.len(),
        "joints": body.joints.iter().map(|row| row.to_vec()).collect::<Vec<_>>(),
        "weights": body.weights.iter().map(|row| row.to_vec()).collect::<Vec<_>>(),
        "morph": {
            "names": ["neutral", "jawOpen", "eyeBlinkLeft"],
            "entries": [[0.01, 0.02, 0.03, 1.0], [0.04, -0.02, 0.01, 2.0]],
            "target_names": ["jawOpen", "eyeBlinkLeft"],
            "glb_deltas": {
                "jawOpen": {"0": [0.01, 0.03, -0.02]},
                "eyeBlinkLeft": {"1": [0.04, 0.01, 0.02]},
            },
        },
    })
}

pub(super) fn assert_vec3(label: &str, got: Vec3, want: Vec3, tol: f32) -> Result<()> {
    let diff = (got - want).abs().max_element();
    ensure!(diff <= tol, "{label}: got {got}, want {want}, diff {diff}");
    Ok(())
}

fn check_bone(
    bone: &super::body_export::BodyBone,
    want: &Value,
    source: &Value,
    rig_scale: f32,
) -> Result<()> {
    let matrix = Mat3::from_cols_array_2d(&bone.matrix());
    let x_axis = matrix.x_axis;
    let z_axis = matrix.z_axis;
    assert_vec3(&format!("{} head(fixture)", bone.name), bone.head, vec3(&source["head"]) * rig_scale, POS_TOL)?;
    assert_vec3(&format!("{} tail(fixture)", bone.name), bone.tail, vec3(&source["tail"]) * rig_scale, POS_TOL)?;
    assert!(
        (bone.roll - source["roll"].as_f64().unwrap() as f32).abs() <= ROLL_TOL,
        "{} roll(fixture)",
        bone.name
    );
    assert_vec3(&format!("{} x_axis", bone.name), x_axis, vec3(&source["x_axis"]), AXIS_TOL)?;
    assert_vec3(&format!("{} z_axis", bone.name), z_axis, vec3(&source["z_axis"]), AXIS_TOL)?;
    assert_vec3(&format!("{} x_axis(json)", bone.name), x_axis, vec3(&want["x_axis"]), JSON_TOL)?;
    assert_vec3(&format!("{} z_axis(json)", bone.name), z_axis, vec3(&want["z_axis"]), JSON_TOL)?;
    Ok(())
}

fn check_bones(body: &BodyExport, verify: &Value, pipeline: &Value) -> Result<()> {
    let rig_scale = verify["source"]["rig_scale"].as_f64().unwrap() as f32;
    let fixture_bones = verify["bones"].as_array().context("verify bones")?;
    assert_eq!(fixture_bones.len(), body.bones.len());
    for (i, (bone, want)) in body.bones.iter().zip(fixture_bones).enumerate() {
        assert_eq!(bone.name, want["name"].as_str().unwrap(), "骨序 {i}");
        let want_parent = want["parent"].as_str().map(str::to_string);
        let got_parent = bone.parent.map(|p| body.bones[p].name.clone());
        assert_eq!(got_parent, want_parent, "{} 父级", bone.name);
        assert_vec3(&format!("{} head(json)", bone.name), bone.head, vec3(&want["head"]), JSON_TOL)?;
        assert_vec3(&format!("{} tail(json)", bone.name), bone.tail, vec3(&want["tail"]), JSON_TOL)?;
        assert!(
            (bone.roll - want["roll"].as_f64().unwrap() as f32).abs() <= JSON_TOL,
            "{} roll(json)",
            bone.name
        );
        let source = &pipeline["bones"][&bone.name];
        assert!(!source.is_null(), "pipeline 夹具缺少 {}", bone.name);
        check_bone(bone, want, source, rig_scale)?;
    }
    Ok(())
}

fn fixture_row(row: &Value, index: &BTreeMap<&str, usize>, root: usize) -> ([f32; 4], [u16; 4]) {
    let mut items: Vec<(usize, f32)> = row
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let pair = entry.as_array().unwrap();
            let name = pair[0].as_str().unwrap();
            let weight = pair[1].as_f64().unwrap() as f32;
            (*index.get(name).unwrap_or_else(|| panic!("未知骨 {name}")), weight)
        })
        .filter(|(_, w)| *w > 0.0)
        .collect();
    items.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    items.truncate(4);
    let sum: f32 = items.iter().map(|x| x.1).sum();
    let mut want = [0f32; 4];
    let mut want_j = [root as u16; 4];
    if sum > 0.0 {
        for (slot, &(bone, weight)) in items.iter().enumerate() {
            want[slot] = weight / sum;
            want_j[slot] = bone as u16;
        }
    } else {
        want[0] = 1.0;
    }
    (want, want_j)
}

fn check_weights(body: &BodyExport, vertices: usize, heat: &Value, verify: &Value) -> Result<()> {
    let groups: Vec<String> = heat["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g.as_str().unwrap().to_string())
        .collect();
    let bone_index: BTreeMap<&str, usize> = body
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.as_str(), i))
        .collect();
    assert_eq!(groups.len(), body.bones.len(), "heat 组数");
    for group in &groups {
        assert!(bone_index.contains_key(group.as_str()), "heat 组 {group} 不在导出骨中");
    }
    let root = *bone_index.get("root.x").unwrap();
    let rows = heat["weights"].as_array().unwrap();
    let want_joints = verify["joints"].as_array().unwrap();
    let want_weights = verify["weights"].as_array().unwrap();
    assert_eq!(rows.len(), vertices);
    assert_eq!(want_joints.len(), vertices);
    assert_eq!(want_weights.len(), vertices);
    for (vert, row) in rows.iter().enumerate() {
        let (want, want_j) = fixture_row(row, &bone_index, root);
        assert_eq!(body.joints[vert], want_j, "顶点 {vert} 关节(fixture)");
        for slot in 0..4 {
            assert!(
                (body.weights[vert][slot] - want[slot]).abs() <= WEIGHT_TOL,
                "顶点 {vert} 槽 {slot} 权重(fixture): got {}, want {}",
                body.weights[vert][slot],
                want[slot]
            );
        }
        let json_joints: Vec<u16> = want_joints[vert]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as u16)
            .collect();
        assert_eq!(body.joints[vert].as_slice(), json_joints.as_slice(), "顶点 {vert} 关节(json)");
        for slot in 0..4 {
            let jw = want_weights[vert][slot].as_f64().unwrap() as f32;
            assert!(
                (body.weights[vert][slot] - jw).abs() <= JSON_TOL,
                "顶点 {vert} 槽 {slot} 权重(json)"
            );
        }
        assert!((body.weights[vert].iter().sum::<f32>() - 1.0).abs() <= 1e-5);
        assert!(
            body.joints[vert].iter().all(|&j| (j as usize) < body.bones.len()),
            "顶点 {vert} 关节越界"
        );
    }
    for (vert, weights) in body.weights.iter().enumerate() {
        let positive: Vec<f32> = weights.iter().copied().filter(|w| *w > 0.0).collect();
        assert!(!positive.is_empty(), "顶点 {vert} 无权重");
        assert!(
            positive.windows(2).all(|w| w[0] >= w[1] - 1e-7),
            "顶点 {vert} 权重未降序"
        );
    }
    Ok(())
}

pub(super) fn node_worlds(doc: &gltf::Gltf) -> Vec<Mat4> {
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
    out.into_iter().map(Option::unwrap).collect()
}

#[test]
fn export_verify_matches_blender_fixtures() -> Result<()> {
    let verify: Value = serde_json::from_slice(VERIFY)?;
    let (body, pipeline, vertices, _triangles, heat) = fixture_body()?;
    let rig_scale = verify["source"]["rig_scale"].as_f64().unwrap() as f32;
    let regenerated = verify_value(&body, rig_scale, vertices.len());
    for key in ["source", "skin_name", "bone_count", "vertex_count", "morph"] {
        assert_eq!(verify[key], regenerated[key], "export_verify.json {key} 与契约不一致");
    }
    assert_eq!(body.missing, Vec::<String>::new());
    assert_eq!(verify["skin_name"], SKIN_NAME);
    assert_eq!(verify["bone_count"].as_u64().unwrap() as usize, body.bones.len());
    assert_eq!(verify["vertex_count"].as_u64().unwrap() as usize, vertices.len());
    assert_eq!(body.joints.len(), vertices.len());
    check_bones(&body, &verify, &pipeline)?;
    check_weights(&body, vertices.len(), &heat, &verify)?;
    Ok(())
}
