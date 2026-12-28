//! 与后台 Blender 原版 ARP 对象级绑定夹具（assets/arp/bind_objects_fixture.json）对照。
//! 覆盖 add_armature_modifiers / bind_finalize / bind_parent 与三者串联流程：
//! modifier 顺序与属性、父级与 parent_inverse/世界矩阵、隐藏/选择/active、
//! 代理骨架删除与 modifier.object 回填、pose_position。

use super::bind_objects::{
    add_armature_modifiers, bind_finalize, bind_parent, BindEngine, BindModifier, BindObject,
    BindPrefs, BindScene, BindState, ModifierType, ObjectType, PosePosition,
};
use glam::Mat4;
use serde_json::Value;

const FIXTURE: &[u8] = include_bytes!("../../../../../../assets/arp/bind_objects_fixture.json");
const MATRIX_TOL: f32 = 1e-4;

fn mat4(value: &Value) -> Mat4 {
    let rows = value.as_array().expect("矩阵为 4x4 行数组");
    let mut cols = [0.0f32; 16];
    for (row_idx, row) in rows.iter().enumerate() {
        let cells = row.as_array().expect("矩阵行");
        for (col_idx, cell) in cells.iter().enumerate() {
            cols[col_idx * 4 + row_idx] = cell.as_f64().expect("矩阵元素") as f32;
        }
    }
    Mat4::from_cols_array(&cols)
}

fn parse_modifier(value: &Value) -> BindModifier {
    BindModifier {
        name: value["name"].as_str().expect("modifier name").to_owned(),
        kind: ModifierType::from_blender(value["type"].as_str().expect("modifier type")),
        object: value["object"].as_str().map(str::to_owned),
        use_deform_preserve_volume: value["preserve"].as_bool().unwrap_or(false),
        show_in_editmode: value["editmode"].as_bool().unwrap_or(false),
        show_on_cage: value["on_cage"].as_bool().unwrap_or(false),
        show_viewport: value["show_viewport"].as_bool().unwrap_or(true),
    }
}

fn parse_object(value: &Value) -> BindObject {
    let pose_position = match value["pose_position"].as_str() {
        Some("REST") => PosePosition::Rest,
        Some("POSE") | None => PosePosition::Pose,
        Some(other) => panic!("未知 pose_position：{other}"),
    };
    let mut object = BindObject::new(
        value["name"].as_str().expect("object name"),
        ObjectType::from_blender(value["type"].as_str().expect("object type")),
    );
    object.modifiers = value["modifiers"]
        .as_array()
        .expect("modifiers")
        .iter()
        .map(parse_modifier)
        .collect();
    object.parent = value["parent"].as_str().map(str::to_owned);
    object.parent_type = value["parent_type"].as_str().expect("parent_type").to_owned();
    object.parent_inverse = mat4(&value["parent_inverse"]);
    object.matrix_world = mat4(&value["matrix_world"]);
    object.pose_position = pose_position;
    object.hide_viewport = value["hide_viewport"].as_bool().unwrap_or(false);
    object.hidden = value["hide_get"].as_bool().unwrap_or(false);
    object.selected = value["selected"].as_bool().unwrap_or(false);
    object
}

fn parse_scene(value: &Value, settings: &Value) -> BindScene {
    let mut scene = BindScene::default();
    scene.active = value["active"].as_str().map(str::to_owned);
    let engine = settings["engine"].as_str().unwrap_or("HEAT_MAP");
    scene.engine = BindEngine::from_blender(engine).expect("绑定引擎");
    scene.preserve_volume = settings["preserve"].as_bool().unwrap_or(true);
    for object in value["objects"].as_array().expect("objects") {
        scene.add_object(parse_object(object));
    }
    scene
}

fn parse_state(value: &Value) -> BindState {
    BindState {
        rig: value["rig"].as_str().map(str::to_owned),
        rig_add: value["rig_add"].as_str().map(str::to_owned),
        rig_original: value["rig_original"].as_str().map(str::to_owned),
        bind_rig: value["bind_rig"].as_bool().unwrap_or(false),
        bind_rig_add: value["bind_rig_add"].as_bool().unwrap_or(false),
        obj_to_skin_save: value["obj_to_skin_save"]
            .as_array()
            .expect("obj_to_skin_save")
            .iter()
            .map(|name| name.as_str().expect("对象名").to_owned())
            .collect(),
    }
}

fn assert_matrix(label: &str, got: Mat4, want: &Value) {
    let want = mat4(want);
    let peak = (got - want)
        .to_cols_array()
        .iter()
        .map(|value| value.abs())
        .fold(0.0f32, f32::max);
    assert!(
        peak <= MATRIX_TOL,
        "{label}: 矩阵差 {peak:e} 超过 {MATRIX_TOL:e}\n got {got:?}\n want {want:?}"
    );
}

fn assert_scene(case_id: &str, scene: &BindScene, want: &Value) {
    assert_eq!(scene.active.as_deref(), want["active"].as_str(), "{case_id}: active");
    let want_objects = want["objects"].as_array().expect("objects");
    assert_eq!(scene.objects.len(), want_objects.len(), "{case_id}: 对象数量");
    for want_obj in want_objects {
        let name = want_obj["name"].as_str().expect("name");
        let got = scene
            .objects
            .get(name)
            .unwrap_or_else(|| panic!("{case_id}: 缺少对象 {name}"));
        let kind = ObjectType::from_blender(want_obj["type"].as_str().expect("type"));
        assert_eq!(got.kind, kind, "{case_id}: {name} type");
        assert_eq!(got.parent.as_deref(), want_obj["parent"].as_str(), "{case_id}: {name} parent");
        assert_eq!(
            got.parent_type,
            want_obj["parent_type"].as_str().expect("parent_type"),
            "{case_id}: {name} parent_type"
        );
        if let Some(pose) = want_obj["pose_position"].as_str() {
            let want_pose = if pose == "REST" { PosePosition::Rest } else { PosePosition::Pose };
            assert_eq!(got.pose_position, want_pose, "{case_id}: {name} pose_position");
        }
        assert_eq!(
            got.hide_viewport,
            want_obj["hide_viewport"].as_bool().expect("hide_viewport"),
            "{case_id}: {name} hide_viewport"
        );
        assert_eq!(
            got.hidden,
            want_obj["hide_get"].as_bool().expect("hide_get"),
            "{case_id}: {name} hide_get"
        );
        assert_eq!(
            got.selected,
            want_obj["selected"].as_bool().expect("selected"),
            "{case_id}: {name} selected"
        );
        assert_matrix(&format!("{case_id}: {name} world"), got.matrix_world, &want_obj["matrix_world"]);
        assert_matrix(
            &format!("{case_id}: {name} parent_inverse"),
            got.parent_inverse,
            &want_obj["parent_inverse"],
        );
        let want_mods: Vec<BindModifier> = want_obj["modifiers"]
            .as_array()
            .expect("modifiers")
            .iter()
            .map(parse_modifier)
            .collect();
        assert_eq!(got.modifiers, want_mods, "{case_id}: {name} modifiers");
    }
}

fn assert_state(case_id: &str, state: &BindState, want: &Value) {
    assert_eq!(state.rig.as_deref(), want["rig"].as_str(), "{case_id}: state.rig");
    assert_eq!(state.rig_add.as_deref(), want["rig_add"].as_str(), "{case_id}: state.rig_add");
    assert_eq!(
        state.rig_original.as_deref(),
        want["rig_original"].as_str(),
        "{case_id}: state.rig_original"
    );
    assert_eq!(state.bind_rig, want["bind_rig"].as_bool().expect("bind_rig"), "{case_id}: bind_rig");
    assert_eq!(
        state.bind_rig_add,
        want["bind_rig_add"].as_bool().expect("bind_rig_add"),
        "{case_id}: bind_rig_add"
    );
    let want_list: Vec<&str> = want["obj_to_skin_save"]
        .as_array()
        .expect("obj_to_skin_save")
        .iter()
        .map(|name| name.as_str().expect("对象名"))
        .collect();
    let got_list: Vec<&str> = state.obj_to_skin_save.iter().map(String::as_str).collect();
    assert_eq!(got_list, want_list, "{case_id}: obj_to_skin_save");
}

#[test]
fn bind_objects_match_blender_fixture() {
    let root: Value = serde_json::from_slice(FIXTURE).expect("对象绑定夹具 JSON");
    let cases = root["cases"].as_array().expect("cases");
    for case in cases {
        let id = case["id"].as_str().expect("id");
        assert_eq!(case["error"].as_str().unwrap_or(""), "", "{id}: 原版夹具出错");
        let settings = &case["settings"];
        let mut scene = parse_scene(&case["before"]["scene"], settings);
        let mut state = parse_state(&case["before"]["state"]);
        let prefs = BindPrefs {
            parent_bound_objects: settings["parent_bound_objects"].as_bool().unwrap_or(true),
        };
        let remove_current = settings["remove_current"].as_bool().unwrap_or(false);
        match case["call"].as_str().expect("call") {
            "add_armature_modifiers" => {
                add_armature_modifiers(&mut scene, &state, remove_current)
                    .unwrap_or_else(|error| panic!("{id}: {error}"));
            }
            "bind_finalize" => {
                bind_finalize(&mut scene, &mut state)
                    .unwrap_or_else(|error| panic!("{id}: {error}"));
            }
            "bind_parent" => {
                bind_parent(&mut scene, &state, &prefs)
                    .unwrap_or_else(|error| panic!("{id}: {error}"));
            }
            "sequence" => {
                add_armature_modifiers(&mut scene, &state, remove_current)
                    .unwrap_or_else(|error| panic!("{id}: {error}"));
                bind_finalize(&mut scene, &mut state)
                    .unwrap_or_else(|error| panic!("{id}: {error}"));
                bind_parent(&mut scene, &state, &prefs)
                    .unwrap_or_else(|error| panic!("{id}: {error}"));
            }
            other => panic!("{id}: 未知调用 {other}"),
        }
        assert_scene(id, &scene, &case["after"]["scene"]);
        assert_state(id, &state, &case["after"]["state"]);
    }
}
