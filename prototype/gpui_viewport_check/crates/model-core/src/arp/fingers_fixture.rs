//! 与后台 Blender 原版 set_fingers 夹具（assets/arp/fingers_fixture.json）对照：
//! 关闭手指时的骨集删除与剩余指骨 parent/connect/deform。

use super::edit_rig::EditRig;
use super::fingers::{set_fingers, FingersEnable};
use serde_json::Value;

const FINGERS: &[u8] = include_bytes!("../../../../../../assets/arp/fingers_fixture.json");

fn enable_from_args(args: &[Value]) -> FingersEnable {
    FingersEnable {
        thumb: args[0].as_bool().unwrap(),
        index: args[1].as_bool().unwrap(),
        middle: args[2].as_bool().unwrap(),
        ring: args[3].as_bool().unwrap(),
        pinky: args[4].as_bool().unwrap(),
    }
}

fn assert_case(case: &Value) {
    let id = case["settings"]["id"].as_str().unwrap();
    let mut rig = EditRig::from_template();
    for call in case["settings"]["calls"].as_array().expect("calls") {
        let side = call[0].as_str().unwrap();
        let enable = enable_from_args(call[1].as_array().expect("args"));
        set_fingers(&mut rig, side, enable).expect("set_fingers 失败");
    }
    let post = case["bones"].as_object().expect("bones 对象");
    let tokens = ["thumb", "index", "middle", "ring", "pinky"];
    let mut survived = 0usize;
    for (name, state) in post {
        survived += 1;
        let idx = rig
            .index_of(name)
            .unwrap_or_else(|| panic!("{id}: 缺少存活骨 {name}"));
        let b = rig.bone(idx);
        assert_eq!(b.deform, state["deform"].as_bool().unwrap(), "{id} {name} deform");
        assert_eq!(b.connect, state["connect"].as_bool().unwrap(), "{id} {name} connect");
        let want_parent = state["parent"].as_str();
        let got_parent = b.parent.map(|p| rig.bone(p).name.as_str());
        assert_eq!(got_parent, want_parent, "{id} {name} parent");
    }
    if id != "fingers_all_true" {
        assert!(post.len() < 128, "{id}: 夹具应关闭部分手指");
    }
    for bone in rig.bones() {
        if tokens.iter().any(|t| bone.name.contains(t)) && !bone.name.contains("_proxy") {
            assert!(
                post.contains_key(&bone.name),
                "{id}: Rust 多出指骨 {}",
                bone.name
            );
        }
    }
    assert!(survived <= 128, "{id}: 存活骨数量异常");
}

#[test]
fn set_fingers_matches_blender_fixture() {
    let root: Value = serde_json::from_slice(FINGERS).expect("手指夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 4, "夹具用例数量");
    for (i, case) in cases.iter().enumerate() {
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "夹具用例 {i} 原版出错");
        assert_case(case);
    }
}
