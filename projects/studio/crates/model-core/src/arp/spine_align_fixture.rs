//! 与后台 Blender 原版 _set_skeleton + _align_spine_limbs 夹具
//! （assets/arp/spine_align_fixture.json，secondary NONE）逐骨对照。

use super::edit_rig::EditRig;
use super::smart_skeleton::{
    apply_set_skeleton, ShouldersAlign, SmartSkeletonSettings, SpineShape,
};
use super::spine_align::{align_spine_limbs, SpineAlignOptions};
use glam::Vec3;
use serde_json::Value;

const SPINE: &[u8] = include_bytes!("../../../../../../assets/arp/spine_fixture.json");
const ALIGN: &[u8] = include_bytes!("../../../../../../assets/arp/spine_align_fixture.json");
const POS_TOL: f32 = 2e-4;
const AXIS_TOL: f32 = 5e-4;
const ROLL_TOL: f32 = 1e-3;

fn vec3(v: &Value) -> Vec3 {
    let a = v.as_array().expect("坐标为数组");
    Vec3::new(
        a[0].as_f64().unwrap() as f32,
        a[1].as_f64().unwrap() as f32,
        a[2].as_f64().unwrap() as f32,
    )
}

fn assert_vec3(label: &str, got: Vec3, want: Vec3, tol: f32) {
    let diff = (got - want).abs().max_element();
    assert!(diff <= tol, "{label}: got {got}, want {want}, diff {diff}");
}

fn parse_shape(name: &str) -> SpineShape {
    match name {
        "STRAIGHT" => SpineShape::Straight,
        "MODEL_FIT" => SpineShape::ModelFit,
        "ARCHED" => SpineShape::Arched,
        other => panic!("未知脊柱形状 {other}"),
    }
}

fn build_from_spine_case(spine_case: &Value) -> EditRig {
    let mut rig = EditRig::from_template();
    let pre = spine_case["pre"].as_object().expect("pre 对象");
    for (name, state) in pre {
        if let Some(idx) = rig.index_of(name) {
            rig.set_state_raw(
                idx,
                vec3(&state["head"]),
                vec3(&state["tail"]),
                state["roll"].as_f64().unwrap() as f32,
                state["connect"].as_bool().unwrap(),
                state["deform"].as_bool().unwrap(),
                state["parent"].as_str(),
            );
        }
    }
    rig.rebuild_children();
    let s = &spine_case["settings"];
    let settings = SmartSkeletonSettings {
        spine_count: s["spine_count"].as_u64().unwrap() as usize,
        spine_shape: parse_shape(s["spine_shape"].as_str().unwrap()),
        root_vertical: s["root_vertical"].as_bool().unwrap(),
        neck_count: 1,
        twist_count: 1,
        shoulders_align: ShouldersAlign::Straight,
    };
    apply_set_skeleton(&mut rig, &settings).expect("骨架重建失败");
    rig
}

fn assert_case(case: &Value, spine_case: &Value) {
    let id = case["settings"]["id"].as_str().unwrap();
    let spine_count = case["settings"]["spine_count"].as_u64().unwrap() as usize;
    let mut rig = build_from_spine_case(spine_case);
    align_spine_limbs(&mut rig, &SpineAlignOptions { spine_count }).expect("align_spine_limbs 失败");
    let post = case["bones"].as_object().expect("bones 对象");
    let mut compared = 0usize;
    for (name, state) in post {
        compared += 1;
        let idx = rig
            .index_of(name)
            .unwrap_or_else(|| panic!("{id}: 结果缺少骨骼 {name}"));
        let b = rig.bone(idx);
        assert_vec3(&format!("{id} {name} head"), b.head, vec3(&state["head"]), POS_TOL);
        assert_vec3(&format!("{id} {name} tail"), b.tail, vec3(&state["tail"]), POS_TOL);
        let want_roll = state["roll"].as_f64().unwrap() as f32;
        assert!(
            (b.roll - want_roll).abs() <= ROLL_TOL,
            "{id} {name} roll: got {}, want {want_roll}",
            b.roll
        );
        assert_vec3(&format!("{id} {name} x_axis"), rig.x_axis(idx), vec3(&state["x_axis"]), AXIS_TOL);
        assert_vec3(&format!("{id} {name} z_axis"), rig.z_axis(idx), vec3(&state["z_axis"]), AXIS_TOL);
        assert_eq!(b.connect, state["connect"].as_bool().unwrap(), "{id} {name} connect");
        assert_eq!(
            b.deform,
            state["deform"].as_bool().unwrap(),
            "{id} {name} deform"
        );
        if name.contains("_ref") || name == "root.x" || name == "spine_01.x" || name == "spine_02.x" {
            let want_parent = state["parent"].as_str();
            let got_parent = b.parent.map(|p| rig.bone(p).name.as_str());
            assert_eq!(got_parent, want_parent, "{id} {name} parent");
        }
    }
    let expected = spine_count * 2;
    assert_eq!(compared, expected, "{id}: 对照骨骼数量");
}

#[test]
fn align_spine_limbs_matches_blender_fixture() {
    let spine_root: Value = serde_json::from_slice(SPINE).expect("脊柱夹具 JSON");
    let spine_cases = spine_root["cases"].as_array().expect("cases");
    let root: Value = serde_json::from_slice(ALIGN).expect("脊柱对齐夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 5, "夹具用例数量");
    for (i, case) in cases.iter().enumerate() {
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "夹具用例 {i} 原版出错");
        let id = case["settings"]["id"].as_str().unwrap();
        let spine_case = spine_cases
            .iter()
            .find(|c| c["settings"]["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("缺少脊柱用例 {id}"));
        assert_case(case, spine_case);
    }
}
