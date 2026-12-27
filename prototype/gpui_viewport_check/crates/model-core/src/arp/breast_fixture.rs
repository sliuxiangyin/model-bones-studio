//! 与后台 Blender 原版 set_breast 夹具（assets/arp/breast_fixture.json）逐骨对照。
//! 夹具在 _set_skeleton（默认脊柱/颈/扭转）之后运行；本测试复用 spine_fixture 的 pre
//! 状态重建同一骨架，再调用 set_breast。

use super::breast::set_breast;
use super::edit_rig::EditRig;
use super::smart_skeleton::{
    apply_set_skeleton, ShouldersAlign, SmartSkeletonSettings, SpineShape,
};
use glam::Vec3;
use serde_json::Value;

const SPINE: &[u8] = include_bytes!("../../../../../../assets/arp/spine_fixture.json");
const BREAST: &[u8] = include_bytes!("../../../../../../assets/arp/breast_fixture.json");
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

fn build_spine_rig(spine_case: &Value) -> EditRig {
    let mut rig = EditRig::from_template();
    let pre = spine_case["pre"].as_object().expect("pre 对象");
    for (name, state) in pre {
        let idx = rig.index_of(name).expect("模板缺少 pre 骨骼");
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
    rig.rebuild_children();
    let s = &spine_case["settings"];
    let settings = SmartSkeletonSettings {
        spine_count: s["spine_count"].as_u64().unwrap() as usize,
        spine_shape: SpineShape::Straight,
        root_vertical: s["root_vertical"].as_bool().unwrap(),
        neck_count: 1,
        twist_count: 1,
        shoulders_align: ShouldersAlign::Straight,
    };
    apply_set_skeleton(&mut rig, &settings).expect("脊柱重建失败");
    rig
}

fn assert_breast_case(case: &Value, spine_cases: &[Value]) {
    let id = case["settings"]["id"].as_str().unwrap();
    let spine_count = case["settings"]["spine_count"].as_u64().unwrap() as usize;
    let wanted_id = format!("c{spine_count}_straight_rv");
    let spine_case = spine_cases
        .iter()
        .find(|c| c["settings"]["id"].as_str() == Some(wanted_id.as_str()))
        .unwrap_or_else(|| panic!("{id}: 缺少脊柱用例 {wanted_id}"));
    let mut rig = build_spine_rig(spine_case);
    set_breast(&mut rig, true, spine_count).expect("set_breast(true) 失败");
    if case["settings"]["disable_after"].as_bool().unwrap() {
        set_breast(&mut rig, false, spine_count).expect("set_breast(false) 失败");
        assert!(case["bones"].as_object().unwrap().is_empty());
        for breast in ["breast_01", "breast_02"] {
            for side in [".l", ".r"] {
                assert!(rig.index_of(&format!("{breast}_ref{side}")).is_none());
                assert!(rig.index_of(&format!("c_{breast}{side}")).is_none());
            }
        }
        return;
    }
    let post = case["bones"].as_object().expect("bones 对象");
    assert_eq!(post.len(), 8, "{id}: 夹具骨骼数");
    for (name, state) in post {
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
        assert_eq!(b.deform, state["deform"].as_bool().unwrap(), "{id} {name} deform");
        let want_parent = state["parent"].as_str();
        let got_parent = b.parent.map(|p| rig.bone(p).name.as_str());
        assert_eq!(got_parent, want_parent, "{id} {name} parent");
    }
}

#[test]
fn breast_matrix_matches_blender_fixture() {
    let spine_root: Value = serde_json::from_slice(SPINE).expect("脊柱夹具 JSON");
    let spine_cases = spine_root["cases"].as_array().expect("cases");
    let root: Value = serde_json::from_slice(BREAST).expect("Breast 夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 3, "夹具用例数量");
    for case in cases {
        assert_eq!(case["error"].as_str().unwrap_or(""), "");
        assert_breast_case(case, spine_cases);
    }
}
