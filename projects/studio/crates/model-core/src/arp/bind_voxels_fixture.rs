//! 与后台 Blender 原版 ARP PSEUDO_VOXELS 夹具（assets/arp/bind_voxels_fixture.json）对照：
//! 主用例体素化几何/清理前后体素权重/最终 skin，以及 data_transfer、clean、fix_verts 专项。

use super::bind_voxels::{bind_voxels, BindVoxelsOptions, PseudoVoxelsType};
use super::edit_rig::EditRig;
use super::mesh_ops::{fix_missing_weights, vertex_group_clean};
use super::twist_weights::{TwistInputs, TwistSide};
use super::weight_mesh::{VGroupMesh, WeightMode};
use super::weight_transfer::{transfer_vgroup_weights, VertMapping};
use glam::Vec3;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/bind_voxels_fixture.json");
const PIPELINE_FIXTURE: &[u8] =
    include_bytes!("../../../../../../assets/arp/pipeline_fixture.json");
const WEIGHT_TOL: f32 = 1e-5;
const VERTEX_TOL: f32 = 1e-5;

fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

fn parse_vertices(value: &Value) -> Vec<Vec3> {
    value.as_array().expect("vertices").iter().map(vec3).collect()
}

fn parse_faces(value: &Value) -> Vec<Vec<u32>> {
    value
        .as_array()
        .expect("polygons")
        .iter()
        .map(|f| {
            f.as_array()
                .expect("face")
                .iter()
                .map(|x| x.as_u64().unwrap() as u32)
                .collect()
        })
        .collect()
}

fn parse_edges(value: &Value) -> Vec<[u32; 2]> {
    value
        .as_array()
        .expect("edges")
        .iter()
        .map(|e| {
            let a = e.as_array().expect("edge");
            [a[0].as_u64().unwrap() as u32, a[1].as_u64().unwrap() as u32]
        })
        .collect()
}

fn parse_groups(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .expect("groups")
        .iter()
        .map(|g| g.as_str().expect("组名"))
        .collect()
}

fn mesh_from(vertices: Option<&Value>, groups: &Value, weights: &Value) -> VGroupMesh {
    let rows = weights.as_array().expect("weights");
    let verts = match vertices {
        Some(v) => parse_vertices(v),
        None => vec![Vec3::ZERO; rows.len()],
    };
    let mut mesh = VGroupMesh::new(verts);
    for name in parse_groups(groups) {
        mesh.new_group(name);
    }
    for (vi, row) in rows.iter().enumerate() {
        for entry in row.as_array().expect("row") {
            let pair = entry.as_array().expect("entry");
            let name = pair[0].as_str().unwrap();
            let weight = pair[1].as_f64().unwrap() as f32;
            let gi = mesh
                .group_index(name)
                .unwrap_or_else(|| panic!("输入缺少组 {name}"));
            mesh.set_weight(vi, gi, weight, WeightMode::Replace);
        }
    }
    mesh
}

fn assert_groups(label: &str, mesh: &VGroupMesh, want: &Value) {
    let want = parse_groups(want);
    let got: Vec<&str> = mesh.groups.iter().map(String::as_str).collect();
    assert_eq!(got, want, "{label}: 组顺序");
}

fn assert_members(label: &str, mesh: &VGroupMesh, rows: &Value, tol: f32) {
    let rows = rows.as_array().expect("weights");
    assert_eq!(mesh.vertices.len(), rows.len(), "{label}: 顶点数");
    let mut worst = 0.0f32;
    let mut detail = String::new();
    for (vi, (row, want_row)) in mesh.memberships.iter().zip(rows).enumerate() {
        let want_row = want_row.as_array().expect("权重行");
        assert_eq!(
            row.len(),
            want_row.len(),
            "{label}: 顶点 {vi} 成员数 got {row:?} want {want_row:?}"
        );
        for (k, &(g, w)) in row.iter().enumerate() {
            let pair = want_row[k].as_array().expect("成员");
            let name = pair[0].as_str().unwrap();
            let want_w = pair[1].as_f64().unwrap() as f32;
            assert_eq!(mesh.groups[g], name, "{label}: 顶点 {vi} 第 {k} 成员顺序");
            let diff = (w - want_w).abs();
            if diff > worst {
                worst = diff;
                detail = format!("顶点 {vi} 组 {name} got {w} want {want_w}");
            }
        }
    }
    assert!(worst <= tol, "{label}: 权重超容差 {worst:e} {detail}");
}

fn assert_vertices(label: &str, got: &[Vec3], want: &Value, tol: f32) {
    let want = parse_vertices(want);
    assert_eq!(got.len(), want.len(), "{label}: 顶点数");
    let mut worst = 0.0f32;
    let mut detail = String::new();
    for (i, (g, w)) in got.iter().zip(&want).enumerate() {
        let diff = (*g - *w).abs().max_element();
        if diff > worst {
            worst = diff;
            detail = format!("顶点 {i} got {g:?} want {w:?}");
        }
    }
    assert!(worst <= tol, "{label}: 坐标超容差 {worst:e} {detail}");
}

fn assert_rig_bones(label: &str, rig: &EditRig, rig_scale: f32, want: &Value) {
    let want = want.as_array().expect("rig_bones");
    let mut gi = 0usize;
    for i in 0..rig.bones().len() {
        let b = rig.bone(i);
        if !b.deform {
            continue;
        }
        let w = want
            .get(gi)
            .unwrap_or_else(|| panic!("{label}: 变形骨多于夹具"));
        assert_eq!(b.name, w["name"].as_str().unwrap(), "{label}: 骨顺序");
        let dh = (b.head * rig_scale - vec3(&w["head_world"])).abs().max_element();
        let dt = (b.tail * rig_scale - vec3(&w["tail_world"])).abs().max_element();
        assert!(dh <= 2e-4 && dt <= 2e-4, "{label}: {} 头尾差 {dh:e}/{dt:e}", b.name);
        assert_eq!(
            b.bbone_segments,
            w["bbone_segments"].as_i64().unwrap() as i32,
            "{label}: {} 段数",
            b.name
        );
        gi += 1;
    }
    assert_eq!(gi, want.len(), "{label}: 变形骨数量");
}

fn pipeline_default() -> Value {
    let root: Value = serde_json::from_slice(PIPELINE_FIXTURE).expect("pipeline 夹具 JSON");
    root["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|c| c["settings"]["id"].as_str() == Some("pipe_default"))
        .expect("pipe_default 用例")
        .clone()
}

fn twist_inputs() -> TwistInputs {
    let side = |s: &str| TwistSide {
        side: s.to_owned(),
        amount: 1,
        previous_amount: None,
    };
    TwistInputs {
        arm: vec![side(".l"), side(".r")],
        leg: vec![side(".l"), side(".r")],
        use_previous: false,
        twist_based: false,
    }
}

#[test]
fn bind_voxels_matches_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("体素夹具 JSON");
    let default_case = pipeline_default();
    let rig_scale = default_case["rig_scale"].as_f64().unwrap() as f32;
    for case in root["cases"].as_array().expect("cases") {
        let id = case["id"].as_str().unwrap();
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "{id}: 原版夹具出错");
        let settings = &case["settings"];
        let remesh_type = match settings["pseudo_voxels_type"].as_str().unwrap() {
            "1" => PseudoVoxelsType::Sharp,
            other => panic!("{id}: 未支持的 pseudo_voxels_type {other}"),
        };
        let options = BindVoxelsOptions {
            remesh_type,
            resolution: settings["pseudo_voxels_resolution"].as_i64().unwrap() as i32,
            improve_twists: settings["improve_twists"].as_bool().unwrap(),
            improve_hips: settings["improve_hips"].as_bool().unwrap(),
            improve_heels: settings["improve_heels"].as_bool().unwrap(),
        };
        let mut rig = super::pipeline_fixture::build_case_rig(&default_case);
        let faces = parse_faces(&case["mesh"]["polygons"]);
        let edges = parse_edges(&case["mesh"]["edges"]);
        let skin = VGroupMesh::new(parse_vertices(&case["mesh"]["vertices"]));
        let result = bind_voxels(
            skin,
            &faces,
            &edges,
            &mut rig,
            rig_scale,
            &options,
            &twist_inputs(),
        )
        .expect("bind_voxels");
        println!("{id}: remesh {:?}, fixed {}", result.remesh, result.fixed_vertices);

        assert_rig_bones(&format!("{id} rig"), &rig, rig_scale, &case["rig_bones"]);

        let vox = &case["voxelized"];
        assert_vertices(&format!("{id} vox"), &result.voxelized_pre_clean.vertices, &vox["vertices"], VERTEX_TOL);
        assert_eq!(result.voxelized_faces, parse_faces(&vox["polygons"]), "{id}: 体素面顺序");
        assert_groups(&format!("{id} vox pre"), &result.voxelized_pre_clean, &case["voxelized_pre_clean"]["groups"]);
        assert_members(&format!("{id} vox pre"), &result.voxelized_pre_clean, &case["voxelized_pre_clean"]["weights"], WEIGHT_TOL);
        assert_groups(&format!("{id} vox clean"), &result.voxelized, &vox["groups"]);
        assert_members(&format!("{id} vox clean"), &result.voxelized, &vox["weights"], WEIGHT_TOL);

        assert_groups(&format!("{id} pre_fix"), &result.skin_pre_fix, &case["pre_fix"]["groups"]);
        assert_members(&format!("{id} pre_fix"), &result.skin_pre_fix, &case["pre_fix"]["weights"], WEIGHT_TOL);
        assert_eq!(result.fixed_vertices, 0, "{id}: fix_verts 不应触发");

        assert_vertices(&format!("{id} skin"), &result.skin.vertices, &case["mesh"]["vertices"], VERTEX_TOL);
        assert_groups(&format!("{id} skin"), &result.skin, &case["mesh"]["groups"]);
        assert_members(&format!("{id} skin"), &result.skin, &case["mesh"]["weights"], WEIGHT_TOL);
    }
}

#[test]
fn data_transfer_matches_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("体素夹具 JSON");
    for case in root["data_transfer_cases"].as_array().expect("dt") {
        let id = case["id"].as_str().unwrap();
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "{id}: 原版夹具出错");
        let mapping = match case["mapping"].as_str().unwrap() {
            "NEAREST" => VertMapping::Nearest,
            "POLYINTERP_NEAREST" => VertMapping::PolyInterpNearest,
            other => panic!("{id}: 未知映射 {other}"),
        };
        let src = mesh_from(
            Some(&case["source"]["vertices"]),
            &case["source"]["groups"],
            &case["source"]["weights"],
        );
        let faces = parse_faces(&case["source"]["faces"]);
        let mut dst = mesh_from(
            Some(&case["dest_input"]["vertices"]),
            &case["dest_input"]["groups"],
            &case["dest_input"]["weights"],
        );
        transfer_vgroup_weights(&src, &faces, &mut dst, mapping).expect("transfer_vgroup_weights");
        assert_groups(id, &dst, &case["dest_output"]["groups"]);
        assert_members(id, &dst, &case["dest_output"]["weights"], WEIGHT_TOL);
    }
}

#[test]
fn vertex_group_clean_matches_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("体素夹具 JSON");
    for case in root["clean_cases"].as_array().expect("clean") {
        let id = case["id"].as_str().unwrap();
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "{id}: 原版夹具出错");
        let mut mesh = mesh_from(None, &case["input"]["groups"], &case["input"]["weights"]);
        vertex_group_clean(
            &mut mesh,
            case["limit"].as_f64().unwrap() as f32,
            case["keep_single"].as_bool().unwrap(),
        );
        assert_groups(id, &mesh, &case["output"]["groups"]);
        assert_members(id, &mesh, &case["output"]["weights"], WEIGHT_TOL);
    }
}

#[test]
fn fix_missing_weights_matches_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("体素夹具 JSON");
    for case in root["fix_cases"].as_array().expect("fix") {
        let id = case["id"].as_str().unwrap();
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "{id}: 原版夹具出错");
        let mut mesh = mesh_from(None, &case["input"]["groups"], &case["input"]["weights"]);
        let edges = parse_edges(&case["input"]["edges"]);
        let fixed = fix_missing_weights(&mut mesh, &edges);
        assert_groups(id, &mesh, &case["output"]["groups"]);
        assert_members(id, &mesh, &case["output"]["weights"], WEIGHT_TOL);
        if id == "fix_two_pass" {
            assert_eq!(fixed, 3, "{id}: 两遍修复顶点数");
        }
    }
}
