//! 与后台 Blender 原版 _set_skeleton + set_spine 脊柱参数矩阵夹具（assets/arp/spine_fixture.json）对照。

use super::edit_rig::EditRig;
use super::smart_skeleton::{
    apply_set_skeleton, ShouldersAlign, SmartSkeletonSettings, SpineShape,
};
use glam::Vec3;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/spine_fixture.json");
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

fn parse_shoulders(name: Option<&str>) -> ShouldersAlign {
    match name.unwrap_or("STRAIGHT") {
        "STRAIGHT" => ShouldersAlign::Straight,
        "MODEL_FIT" => ShouldersAlign::ModelFit,
        "TILTED" => ShouldersAlign::Tilted,
        other => panic!("未知锁骨对齐 {other}"),
    }
}

fn assert_case(case: &Value, case_id: &str) {
    let mut rig = EditRig::from_template();
    let pre = case["pre"].as_object().expect("pre 对象");
    for (name, state) in pre {
        let idx = rig
            .index_of(name)
            .unwrap_or_else(|| panic!("{case_id}: 模板缺少 {name}"));
        let parent = state["parent"].as_str();
        if let Some(p) = parent {
            assert!(rig.index_of(p).is_some(), "{case_id}: 缺少父骨 {p}");
        }
        rig.set_state_raw(
            idx,
            vec3(&state["head"]),
            vec3(&state["tail"]),
            state["roll"].as_f64().unwrap() as f32,
            state["connect"].as_bool().unwrap(),
            state["deform"].as_bool().unwrap(),
            parent,
        );
    }
    rig.rebuild_children();

    let s = &case["settings"];
    let settings = SmartSkeletonSettings {
        spine_count: s["spine_count"].as_u64().unwrap() as usize,
        spine_shape: parse_shape(s["spine_shape"].as_str().unwrap()),
        root_vertical: s["root_vertical"].as_bool().unwrap(),
        neck_count: 1,
        twist_count: 1,
        shoulders_align: parse_shoulders(s["shoulders_align"].as_str()),
    };
    apply_set_skeleton(&mut rig, &settings)
        .unwrap_or_else(|e| panic!("{case_id}: apply_set_skeleton 失败: {e}"));

    let post = case["bones"].as_object().expect("bones 对象");
    for (name, state) in post {
        let idx = rig
            .index_of(name)
            .unwrap_or_else(|| panic!("{case_id}: 结果缺少骨骼 {name}"));
        let b = rig.bone(idx);
        assert_vec3(&format!("{case_id} {name} head"), b.head, vec3(&state["head"]), POS_TOL);
        assert_vec3(&format!("{case_id} {name} tail"), b.tail, vec3(&state["tail"]), POS_TOL);
        let want_roll = state["roll"].as_f64().unwrap() as f32;
        assert!(
            (b.roll - want_roll).abs() <= ROLL_TOL,
            "{case_id} {name} roll: got {}, want {want_roll}",
            b.roll
        );
        assert_vec3(
            &format!("{case_id} {name} x_axis"),
            rig.x_axis(idx),
            vec3(&state["x_axis"]),
            AXIS_TOL,
        );
        assert_vec3(
            &format!("{case_id} {name} z_axis"),
            rig.z_axis(idx),
            vec3(&state["z_axis"]),
            AXIS_TOL,
        );
        assert_eq!(
            b.connect,
            state["connect"].as_bool().unwrap(),
            "{case_id} {name} connect"
        );
        assert_eq!(
            b.deform,
            state["deform"].as_bool().unwrap(),
            "{case_id} {name} deform"
        );
        // 参考骨及 pre 已有骨骼的父级可直接对照；新建变形骨的父级是控制器（首期不建）。
        if name.contains("_ref") || pre.contains_key(name) {
            let want_parent = state["parent"].as_str();
            let got_parent = b.parent.map(|p| rig.bone(p).name.as_str());
            assert_eq!(got_parent, want_parent, "{case_id} {name} parent");
        }
    }
}

#[test]
fn set_skeleton_spine_matrix_matches_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 12, "夹具用例数量");
    for (i, case) in cases.iter().enumerate() {
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "夹具用例 {i} 原版出错");
        let case_id = case["settings"]["id"].as_str().unwrap_or("case");
        assert_case(case, case_id);
    }
}
