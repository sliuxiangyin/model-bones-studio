//! 与后台 Blender 原版 ARP `_bind_to_rig` HEAT_MAP 夹具（assets/arp/bind_heat_fixture.json）对照。
//! 夹具对合成身体网格（162 顶点/320 三角形）跑 `bind_prepare` 变形骨段 +
//! `parent_set(ARMATURE_AUTO)` + 可选 `bind_improve_weights` 身体段，逐组顺序与逐顶点权重对照。

use super::bind_heat::{
    bind_mesh_heat, improve_bound_weights, prepare_heat_bind, BindHeatOptions,
};
use super::twist_weights::{TwistInputs, TwistSide};
use super::weight_mesh::VGroupMesh;
use glam::Vec3;
use serde_json::Value;
use std::collections::BTreeMap;

const HEAT_FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/bind_heat_fixture.json");
const PIPELINE_FIXTURE: &[u8] =
    include_bytes!("../../../../../../assets/arp/pipeline_fixture.json");
const WEIGHT_TOL: f32 = 1e-5;

pub(super) fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

pub(super) fn mesh_rows(mesh: &VGroupMesh) -> Vec<BTreeMap<String, f32>> {
    (0..mesh.vertices.len())
        .map(|vert| {
            mesh.memberships[vert]
                .iter()
                .filter(|&&(_, w)| w != 0.0)
                .map(|&(g, w)| (mesh.groups[g].clone(), w))
                .collect()
        })
        .collect()
}

pub(super) fn fixture_rows(case: &Value) -> Vec<BTreeMap<String, f32>> {
    case["weights"]
        .as_array()
        .expect("weights")
        .iter()
        .map(|row| {
            row.as_array()
                .expect("row")
                .iter()
                .map(|entry| {
                    let pair = entry.as_array().expect("entry");
                    (
                        pair[0].as_str().unwrap().to_owned(),
                        pair[1].as_f64().unwrap() as f32,
                    )
                })
                .collect()
        })
        .collect()
}

pub(super) fn assert_rows(label: &str, got: &[BTreeMap<String, f32>], want: &[BTreeMap<String, f32>]) {
    assert_eq!(got.len(), want.len(), "{label}: 顶点数");
    let mut over = 0usize;
    let mut worst = String::new();
    let mut peak = 0f32;
    for (vert, (a, b)) in got.iter().zip(want).enumerate() {
        for key in a.keys().chain(b.keys()) {
            let ga = a.get(key).copied().unwrap_or(0.0);
            let wa = b.get(key).copied().unwrap_or(0.0);
            let diff = (ga - wa).abs();
            if diff > WEIGHT_TOL {
                over += 1;
            }
            if diff > peak {
                peak = diff;
                worst = format!("顶点 {vert} 组 {key} got {ga} want {wa}");
            }
        }
    }
    assert_eq!(over, 0, "{label}: 超容差 {over} 项，最大 {peak:e} {worst}");
}

pub(super) fn pipeline_default() -> Value {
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
fn bind_heat_matches_blender_fixture() {
    let heat_root: Value = serde_json::from_slice(HEAT_FIXTURE).expect("热权重夹具 JSON");
    let cases = heat_root["cases"].as_array().expect("cases");
    let default_case = pipeline_default();
    for case in cases {
        let id = case["id"].as_str().unwrap();
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "{id}: 原版夹具出错");
        let mut rig = super::pipeline_fixture::build_case_rig(&default_case);
        let settings = &case["settings"];
        let options = BindHeatOptions {
            improve_hips: settings["improve_hips"].as_bool().unwrap(),
            improve_heels: settings["improve_heels"].as_bool().unwrap(),
        };
        let rig_scale = default_case["rig_scale"].as_f64().unwrap() as f32;
        let prepared = prepare_heat_bind(&mut rig, rig_scale, options);
        let want_bones = case["rig_bones"].as_array().expect("rig_bones");
        let got_names: Vec<&str> = prepared.bones.iter().map(|(n, _, _)| n.as_str()).collect();
        let want_names: Vec<&str> = want_bones
            .iter()
            .map(|b| b["name"].as_str().unwrap())
            .collect();
        assert_eq!(got_names, want_names, "{id}: 变形骨顺序");
        for (got, want) in prepared.bones.iter().zip(want_bones) {
            let (name, head, tail) = got;
            let dh = (head - vec3(&want["head_world"])).abs().max_element();
            let dt = (tail - vec3(&want["tail_world"])).abs().max_element();
            assert!(dh <= 2e-4 && dt <= 2e-4, "{id}: {name} head/tail 差 {dh}/{dt}");
            if dh > 1e-5 || dt > 1e-5 {
                println!("{id}: {name} head/tail 差 {dh:e}/{dt:e}");
            }
        }
        let vertices: Vec<Vec3> = case["mesh"]["vertices"]
            .as_array()
            .expect("vertices")
            .iter()
            .map(vec3)
            .collect();
        let triangles: Vec<[u32; 3]> = case["mesh"]["triangles"]
            .as_array()
            .expect("triangles")
            .iter()
            .map(|t| {
                let ids = t.as_array().unwrap();
                [0, 1, 2].map(|i| ids[i].as_u64().unwrap() as u32)
            })
            .collect();
        let split = settings["split"].as_bool().unwrap_or(false);
        let mut mesh =
            bind_mesh_heat(&vertices, &triangles, &prepared, split).expect("bind_mesh_heat");
        let want_groups: Vec<&str> = case["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g.as_str().unwrap())
            .collect();
        if !settings["improve_twists"].as_bool().unwrap() {
            let got_groups: Vec<&str> = mesh.groups.iter().map(String::as_str).collect();
            assert_eq!(got_groups, want_groups, "{id}: 热绑定组顺序");
            assert_rows(&format!("{id} heat"), &mesh_rows(&mesh), &fixture_rows(case));
            continue;
        }
        improve_bound_weights(
            &mut mesh,
            &prepared.bones,
            &twist_inputs(),
            &prepared,
            true,
        )
        .expect("improve_bound_weights");
        let got_groups: Vec<&str> = mesh.groups.iter().map(String::as_str).collect();
        assert_eq!(got_groups, want_groups, "{id}: 改善后组顺序");
        assert_rows(&format!("{id} improve"), &mesh_rows(&mesh), &fixture_rows(case));
    }
}
