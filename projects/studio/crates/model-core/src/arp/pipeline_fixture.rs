//! 与后台 Blender 原版 Smart 身体全链路变形骨夹具（assets/arp/pipeline_fixture.json）对照。
//!
//! 夹具为 _match_ref + _set_skeleton + _align_arm/leg/spine/head_limbs（+ set_breast），
//! secondary NONE，5 组参数（默认 / 4 段 MODEL_FIT+twist2+neck2+TILTED+Breast /
//! 6 段 ARCHED+twist3+neck3 / fingers_to_detect=4 / fingers_enable=False），逐
//! `use_deform` 骨对照。

use super::arm_align::ArmAlignOptions;
use super::body_markers::BodyMarkers;
use super::edit_rig::EditRig;
use super::leg_align::LegAlignOptions;
use super::pipeline::{build_rig, RigOptions};
use super::smart_skeleton::{ShouldersAlign, SmartSkeletonSettings, SpineShape};
use glam::Vec3;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/pipeline_fixture.json");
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

fn parse_shoulders(name: &str) -> ShouldersAlign {
    match name {
        "STRAIGHT" => ShouldersAlign::Straight,
        "MODEL_FIT" => ShouldersAlign::ModelFit,
        "TILTED" => ShouldersAlign::Tilted,
        other => panic!("未知锁骨对齐 {other}"),
    }
}

fn markers_of(case: &Value) -> BodyMarkers {
    let mut markers = BodyMarkers::new();
    for (name, value) in case["markers"].as_object().expect("markers") {
        markers.insert(name.clone(), vec3(value));
    }
    markers
}

fn options_of(case: &Value) -> RigOptions {
    let s = &case["settings"];
    let m = &case["match_settings"];
    let twist_count = s["twist_count"].as_u64().unwrap() as usize;
    RigOptions {
        rig_scale: case["rig_scale"].as_f64().unwrap() as f32,
        fingers_enable: m["fingers_enable"].as_bool().unwrap(),
        fingers_to_detect: m["fingers_to_detect"].as_u64().unwrap() as u8,
        smart_depth: m["smart_depth"].as_bool().unwrap(),
        skeleton: SmartSkeletonSettings {
            spine_count: s["spine_count"].as_u64().unwrap() as usize,
            spine_shape: parse_shape(s["spine_shape"].as_str().unwrap()),
            root_vertical: s["root_vertical"].as_bool().unwrap(),
            neck_count: s["neck_count"].as_u64().unwrap() as usize,
            twist_count,
            shoulders_align: parse_shoulders(s["shoulders_align"].as_str().unwrap()),
        },
        arm: ArmAlignOptions { twist_count, retro_axes: false, auto_ik_roll: true },
        leg: LegAlignOptions { twist_count, auto_ik_roll: true },
        breast: s["breast"].as_bool().unwrap(),
    }
}

fn foot_dir_of(case: &Value) -> [Vec3; 2] {
    let fd = case["match_settings"]["foot_dir"].as_array().expect("foot_dir");
    [vec3(&fd[0]), vec3(&fd[1])]
}

fn deform_names(rig: &EditRig) -> Vec<String> {
    let mut names: Vec<String> = rig
        .bones()
        .iter()
        .filter(|b| b.deform)
        .map(|b| b.name.clone())
        .collect();
    names.sort();
    names
}

fn assert_bone(case_id: &str, rig: &EditRig, name: &str, state: &Value) {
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
    assert_vec3(&format!("{case_id} {name} x_axis"), rig.x_axis(idx), vec3(&state["x_axis"]), AXIS_TOL);
    assert_vec3(&format!("{case_id} {name} z_axis"), rig.z_axis(idx), vec3(&state["z_axis"]), AXIS_TOL);
    assert_eq!(b.connect, state["connect"].as_bool().unwrap(), "{case_id} {name} connect");
    assert_eq!(b.deform, state["deform"].as_bool().unwrap(), "{case_id} {name} deform");
    let got_parent = b.parent.map(|p| rig.bone(p).name.clone());
    match state["parent"].as_str() {
        Some(want) => {
            assert_eq!(got_parent.as_deref(), Some(want), "{case_id} {name} parent");
        }
        None => assert_eq!(got_parent, None, "{case_id} {name} 无父级"),
    }
}

/// 由夹具 case 重建 Rust 侧全链路骨架（供其它夹具测试复用）。
pub(super) fn build_case_rig(case: &Value) -> EditRig {
    let case_id = case["settings"]["id"].as_str().unwrap_or("case");
    let markers = markers_of(case);
    let opts = options_of(case);
    let foot_dir = foot_dir_of(case);
    build_rig(&markers, foot_dir, &opts)
        .unwrap_or_else(|e| panic!("{case_id}: build_rig 失败: {e}"))
}

fn assert_case(case: &Value) {
    let case_id = case["settings"]["id"].as_str().unwrap_or("case");
    let rig = build_case_rig(case);
    assert_generated_bones(case_id, &rig, case);
}

#[test]
fn spine_switch_matches_blender() {
    let states: Vec<Value> = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/spine_switch_fixture.json"
    ))
    .unwrap();
    let mut rig = switch_input(&states[0]);
    let steps = [
        (6, true, true, true), (4, false, false, true), (4, false, true, false),
        (5, true, true, false), (3, true, true, true),
    ];
    assert_eq!(states.len(), steps.len() + 1);
    for (i, (count, grid, preserve, bottom)) in steps.into_iter().enumerate() {
        super::smart_skeleton::set_spine(&mut rig, count, grid, preserve, bottom).unwrap();
        assert_switch(&rig, &states, i);
    }
}

#[test]
fn twist_switch_matches_blender() {
    let states: Vec<Value> = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/twist_switch_fixture.json"
    )).unwrap();
    let mut rig = switch_input(&states[0]);
    let steps = [[4, 2, 3, 1], [2, 4, 1, 3], [3, 1, 4, 2], [1; 4]];
    assert_eq!(states.len(), steps.len() + 1);
    for (i, counts) in steps.into_iter().enumerate() {
        for (j, side) in [".l", ".r"].into_iter().enumerate() {
            super::twist::set_arm_twist(&mut rig, counts[j], side).unwrap();
            super::twist::set_leg_twist(&mut rig, counts[j + 2], side).unwrap();
        }
        assert_switch(&rig, &states, i);
    }
}

fn switch_input(initial: &Value) -> EditRig {
    let mut rig = EditRig::from_template();
    for (name, b) in initial.as_object().unwrap() {
        rig.set_state_raw(
            rig.index_of(name).unwrap(), vec3(&b["head"]), vec3(&b["tail"]),
            b["roll"].as_f64().unwrap() as f32, b["connect"].as_bool().unwrap(),
            b["deform"].as_bool().unwrap(), b["parent"].as_str(),
        );
    }
    rig
}

fn assert_switch(rig: &EditRig, states: &[Value], i: usize) {
    let expected = states[i + 1].as_object().unwrap();
    for (name, state) in expected {
        if let Some(parent) = state["parent"].as_str() {
            assert!(rig.index_of(parent).is_some(), "{name} missing parent {parent}");
        }
        assert_bone(&format!("step {i}"), rig, name, state);
    }
    for name in states.iter().flat_map(|s| s.as_object().unwrap().keys()) {
        assert_eq!(rig.index_of(name).is_some(), expected.contains_key(name), "{i} {name}");
    }
}

#[test]
fn legacy_digits_match_blender_pipeline() {
    let data: Value = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/legacy_digits_fixture.json"
    ))
    .unwrap();
    let cases = data["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 6);
    for (i, (case, count)) in cases.iter().zip([37, 43, 51].into_iter().cycle()).enumerate() {
        let alignment = ["STRAIGHT", "MODEL_FIT"][i / 3];
        assert_eq!(case["settings"]["shoulders_align"], alignment);
        assert_eq!(case["error"], "");
        assert_eq!(case["match_settings"]["fingers_to_detect"], i % 3 + 1);
        assert_eq!(case["bones"].as_object().unwrap().len(), count);
        assert_case(case);
    }
}

#[test]
fn asymmetric_toes_match_blender_pipeline() {
    let case: Value = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/toe_pipeline_fixture.json"
    )).unwrap();
    assert_toes(&case);
}

#[test]
fn toe_matrix_matches_blender_pipeline() {
    let cases: Vec<Value> = serde_json::from_slice(include_bytes!(
        "../../../../../../assets/arp/toe_matrix_fixture.json"
    )).unwrap();
    assert_eq!(cases.len(), 4);
    for (case, expected) in cases.iter().zip([90, 105, 61, 84]) {
        assert_eq!(case["bones"].as_object().unwrap().len(), expected);
        assert_toes(case);
    }
}

fn assert_toes(case: &Value) {
    assert_eq!(case["error"], "");
    let rig = super::pipeline::build_rig_with_toes(
        &markers_of(case), foot_dir_of(case), &options_of(case),
        [[true; 5], [true, false, true, false, false]],
    ).unwrap();
    assert_generated_bones(case["settings"]["id"].as_str().unwrap(), &rig, case);
}

fn assert_generated_bones(case_id: &str, rig: &EditRig, case: &Value) {
    let post = case["bones"].as_object().expect("bones 对象");
    let mut want_names: Vec<String> = post.keys().cloned().collect();
    want_names.sort();
    let got_names = deform_names(&rig);
    assert_eq!(got_names, want_names, "{case_id}: 变形骨名单不一致");
    for (name, state) in post {
        assert_bone(case_id, &rig, name, state);
    }
}

#[test]
fn smart_pipeline_matches_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 5, "夹具用例数量");
    for case in cases {
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "原版夹具不应出错");
        assert_case(case);
    }
}
