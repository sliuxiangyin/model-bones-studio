//! 与后台 Blender 原版 _set_skeleton + _align_leg_limbs 夹具
//! （assets/arp/leg_align_fixture.json，secondary NONE）逐骨对照。

use super::edit_rig::EditRig;
use super::leg_align::{align_leg_limbs, LegAlignOptions};
use super::smart_skeleton::{
    apply_set_skeleton, ShouldersAlign, SmartSkeletonSettings, SpineShape,
};
use glam::Vec3;
use serde_json::Value;

const SPINE: &[u8] = include_bytes!("../../../../../../assets/arp/spine_fixture.json");
const LEG: &[u8] = include_bytes!("../../../../../../assets/arp/leg_align_fixture.json");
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

fn apply_pre(rig: &mut EditRig, pre: &serde_json::Map<String, Value>) {
    for (name, state) in pre {
        let Some(idx) = rig.index_of(name) else {
            continue;
        };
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

fn build_rig(spine_case: &Value, leg_case: &Value, twist_count: usize) -> EditRig {
    let mut rig = EditRig::from_template();
    apply_pre(&mut rig, spine_case["pre"].as_object().expect("pre 对象"));
    apply_pre(&mut rig, leg_case["pre"].as_object().expect("leg pre 对象"));
    rig.rebuild_children();
    let settings = SmartSkeletonSettings {
        spine_count: 3,
        spine_shape: SpineShape::Straight,
        root_vertical: true,
        neck_count: 1,
        twist_count,
        shoulders_align: ShouldersAlign::Straight,
    };
    apply_set_skeleton(&mut rig, &settings).expect("骨架重建失败");
    rig
}

fn is_numbered_twist(base: &str, prefix: &str) -> bool {
    base.strip_prefix(prefix)
        .map_or(false, |n| n.parse::<usize>().is_ok())
}

fn is_target(name: &str) -> bool {
    let Some(base) = name
        .strip_suffix(".l")
        .or_else(|| name.strip_suffix(".r"))
    else {
        return false;
    };
    matches!(
        base,
        "thigh"
            | "leg"
            | "foot"
            | "toes_01"
            | "thigh_ref"
            | "leg_ref"
            | "foot_ref"
            | "toes_ref"
            | "thigh_twist"
            | "thigh_stretch"
            | "leg_twist"
            | "leg_stretch"
    ) || is_numbered_twist(base, "thigh_twist_")
        || is_numbered_twist(base, "leg_twist_")
}

fn assert_case(case: &Value, spine_case: &Value) {
    let id = case["settings"]["id"].as_str().unwrap();
    let twist_count = case["settings"]["twist_count"].as_u64().unwrap() as usize;
    let mut rig = build_rig(spine_case, case, twist_count);
    let opts = LegAlignOptions {
        twist_count,
        ..Default::default()
    };
    align_leg_limbs(&mut rig, &opts).expect("align_leg_limbs 失败");
    let post = case["bones"].as_object().expect("bones 对象");
    let mut compared = 0usize;
    for (name, state) in post {
        if !is_target(name) {
            continue;
        }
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
        let want_parent = state["parent"].as_str();
        let got_parent = b.parent.map(|p| rig.bone(p).name.as_str());
        assert_eq!(got_parent, want_parent, "{id} {name} parent");
    }
    let expected = if twist_count == 1 { 24 } else { 28 };
    assert_eq!(compared, expected, "{id}: 对照骨骼数量");
}

#[test]
fn align_leg_limbs_matches_blender_fixture() {
    let spine_root: Value = serde_json::from_slice(SPINE).expect("脊柱夹具 JSON");
    let spine_cases = spine_root["cases"].as_array().expect("cases");
    let spine_case = spine_cases
        .iter()
        .find(|c| c["settings"]["id"].as_str() == Some("c3_straight_rv"))
        .expect("缺少脊柱用例 c3_straight_rv");
    let root: Value = serde_json::from_slice(LEG).expect("腿部对齐夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 2, "夹具用例数量");
    for (i, case) in cases.iter().enumerate() {
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "夹具用例 {i} 原版出错");
        assert_case(case, spine_case);
    }
}
