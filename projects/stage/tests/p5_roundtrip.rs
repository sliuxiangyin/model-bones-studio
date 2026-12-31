//! P5.1 / A51 往返：三机位与默认机位保存重开、视图/投影矩阵对照、旧场景兼容与非法文档拒绝。

#[path = "p5_common/mod.rs"]
mod common;

use std::{collections::BTreeMap, fs, path::Path};

use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use stage::{
    asset::AssetCache,
    camera::{Camera, CameraMode, OutputAspect},
    editor::{Command, EditorSession, Mode},
};

use common::{TestDir, three_camera_config, write_project};

fn open(session: &mut EditorSession, path: &Path) -> anyhow::Result<String> {
    let mut cache = AssetCache::new();
    let mut loader = |asset: &Path| cache.load(asset);
    stage::persist::open_scene_file(session, path, &mut loader)
}

fn save(session: &mut EditorSession) -> stage::persist::SaveReport {
    stage::persist::save_scene_file(session, None, None).expect("保存场景应成功")
}

fn matrix_delta(a: Mat4, b: Mat4) -> f32 {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array().iter())
        .map(|(left, right)| (left - right).abs())
        .fold(0.0f32, f32::max)
}

fn vec3_delta(a: [f32; 3], b: [f32; 3]) -> f32 {
    (Vec3::from_array(a) - Vec3::from_array(b))
        .abs()
        .max_element()
}

fn write_variant(
    dir: &Path,
    name: &str,
    cameras: &str,
    default_camera: &str,
) -> std::path::PathBuf {
    let document = format!(
        r#"{{
  "version": 1,
  "assets": [{{"id": "tri", "path": "assets/tri.glb"}}],
  "objects": [
    {{"id": "orb", "name": "圆形目标", "asset": "tri", "parent": null, "translation": [0.0, 0.5, -1.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0], "visible": true, "locked": false}}
  ],
  "lights": [],
  "environment": {{}},
  "cameras": {cameras},
  "default_camera": {default_camera}
}}
"#
    );
    let path = dir.join(name);
    fs::write(&path, document).expect("写变体场景");
    path
}

#[test]
fn reopen_three_cameras_preserves_matrices_default_and_fields() {
    let dir = TestDir::acquire("p5-roundtrip");
    let (cameras, default) = three_camera_config();
    let scene = write_project(dir.path(), cameras, default);

    let mut first = EditorSession::new(Mode::Edit);
    first.set_viewport(1280, 720).unwrap();
    open(&mut first, &scene).expect("打开三机位场景");
    assert_eq!(first.camera_presets().len(), 3);
    assert_eq!(first.default_camera_id().as_deref(), Some("cam-target"));
    assert_eq!(first.active_camera(), Some("cam-target"));
    assert_eq!(first.observe_mode(), CameraMode::Target);
    assert_eq!(first.output_aspect(), Some(OutputAspect::Portrait9x16));
    assert_eq!(first.target_object(), Some("orb"));
    assert_eq!(first.camera_warning(), None);

    let config = first.camera_config().unwrap();
    let fixed = config.get("cam-fixed").unwrap();
    assert_eq!(fixed.mode, CameraMode::Fixed);
    assert_eq!(fixed.aspect, Some(OutputAspect::Landscape16x9));
    assert_eq!(fixed.near, Some(0.1));
    assert_eq!(fixed.far, Some(80.0));
    assert!(fixed.rotation.is_some());
    let target = config.get("cam-target").unwrap();
    assert_eq!(target.mode, CameraMode::Target);
    assert_eq!(target.aspect, Some(OutputAspect::Portrait9x16));
    assert_eq!(target.target_object.as_deref(), Some("orb"));
    assert_eq!(target.transition_secs, Some(0.75));
    let turn = config.get("cam-turn").unwrap();
    assert_eq!(turn.transition_secs, Some(1.0));
    assert_eq!(turn.near, Some(0.2));
    assert_eq!(turn.far, Some(120.0));

    // 打开时默认机位的镜头矩阵。
    let default_camera = *first.camera();
    let default_view = default_camera.view();
    let default_projection = default_camera.projection();

    // 逐个切换记录矩阵；默认机位重切后与打开时矩阵逐元素差 <= 1e-5。
    first
        .apply(Command::ViewSwitchCamera {
            id: "cam-target".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    assert!(
        matrix_delta(first.camera().view(), default_view) <= 1e-5,
        "默认机位重切视图矩阵差 {}",
        matrix_delta(first.camera().view(), default_view)
    );
    assert!(
        matrix_delta(first.camera().projection(), default_projection) <= 1e-5,
        "默认机位重切投影矩阵差 {}",
        matrix_delta(first.camera().projection(), default_projection)
    );

    struct Snapshot {
        camera: Camera,
        view: Mat4,
        projection: Mat4,
    }
    let mut snapshots: BTreeMap<String, Snapshot> = BTreeMap::new();
    for id in ["cam-fixed", "cam-target", "cam-turn"] {
        first
            .apply(Command::ViewSwitchCamera {
                id: id.into(),
                transition_secs: Some(0.0),
            })
            .unwrap();
        let preset = first.camera_config().unwrap().get(id).unwrap().clone();
        assert_eq!(first.active_camera(), Some(id));
        assert_eq!(first.output_aspect(), preset.aspect);
        let actual = *first.camera();
        assert!(vec3_delta(actual.position.to_array(), preset.position) <= 1e-5);
        assert!((actual.fov_y_degrees - preset.fov_y).abs() <= 1e-5);
        assert_eq!(Some(actual.near), preset.near);
        assert_eq!(Some(actual.far), preset.far);
        if let Some(rotation) = preset.rotation_quat() {
            let angle = actual.orientation().angle_between(rotation).to_degrees();
            assert!(angle <= 0.01, "{id} 朝向差 {angle}°");
        }
        if preset.mode == CameraMode::Target {
            assert_eq!(first.observe_mode(), CameraMode::Target);
            assert!((actual.target - Vec3::new(0.0, 0.5, -1.0)).length() <= 1e-5);
        }
        snapshots.insert(
            id.into(),
            Snapshot {
                camera: actual,
                view: actual.view(),
                projection: actual.projection(),
            },
        );
    }

    let report = save(&mut first);
    assert!(report.outcome.temp_checked);
    let raw: Value = serde_json::from_str(&fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(raw["cameras"].as_array().unwrap().len(), 3);
    assert_eq!(raw["default_camera"], Value::String("cam-target".into()));
    assert_eq!(raw["cameras"][2]["future_field"]["keep"], Value::Bool(true));
    assert_eq!(raw["cameras"][2]["id"], Value::String("cam-turn".into()));
    assert_eq!(raw["cameras"][2]["mode"], Value::String("free".into()));
    assert_eq!(raw["cameras"][0]["aspect"], Value::String("16:9".into()));
    assert_eq!(raw["cameras"][1]["aspect"], Value::String("9:16".into()));
    assert_eq!(raw["cameras"][1]["mode"], Value::String("target".into()));
    assert_eq!(
        raw["cameras"][1]["target_object"],
        Value::String("orb".into())
    );

    // 独立会话重开：作者字段、默认机位与每个机位的视图/投影矩阵一致。
    let mut second = EditorSession::new(Mode::Edit);
    second.set_viewport(1280, 720).unwrap();
    open(&mut second, &scene).expect("重开保存后的三机位场景");
    assert_eq!(second.default_camera_id().as_deref(), Some("cam-target"));
    assert_eq!(second.active_camera(), Some("cam-target"));
    assert_eq!(second.output_aspect(), Some(OutputAspect::Portrait9x16));
    assert_eq!(second.observe_mode(), CameraMode::Target);
    assert_eq!(second.target_object(), Some("orb"));
    let reopened = second.camera_config().unwrap();
    for id in ["cam-fixed", "cam-target", "cam-turn"] {
        let left = config.get(id).unwrap();
        let right = reopened.get(id).unwrap();
        assert_eq!(left.id, right.id);
        assert_eq!(left.mode, right.mode);
        assert_eq!(left.aspect, right.aspect);
        assert_eq!(left.near, right.near);
        assert_eq!(left.far, right.far);
        assert_eq!(left.target_object, right.target_object);
        assert_eq!(left.transition_secs, right.transition_secs);
        assert!(vec3_delta(left.position, right.position) <= 1e-6);
        assert!(vec3_delta(left.target, right.target) <= 1e-6);
        assert!((left.fov_y - right.fov_y).abs() <= 1e-6);
        if let (Some(a), Some(b)) = (left.rotation_quat(), right.rotation_quat()) {
            assert!(a.angle_between(b).to_degrees() <= 0.001);
        } else {
            assert_eq!(left.rotation.is_some(), right.rotation.is_some());
        }
    }

    for id in ["cam-fixed", "cam-target", "cam-turn"] {
        second
            .apply(Command::ViewSwitchCamera {
                id: id.into(),
                transition_secs: Some(0.0),
            })
            .unwrap();
        let expected = &snapshots[id];
        let actual = second.camera();
        assert!(
            vec3_delta(
                actual.position.to_array(),
                expected.camera.position.to_array()
            ) <= 1e-5,
            "{id} 重开位置差 {}",
            vec3_delta(
                actual.position.to_array(),
                expected.camera.position.to_array()
            )
        );
        assert!(
            vec3_delta(actual.target.to_array(), expected.camera.target.to_array()) <= 1e-5,
            "{id} 重开目标差 {}",
            vec3_delta(actual.target.to_array(), expected.camera.target.to_array())
        );
        assert!((actual.fov_y_degrees - expected.camera.fov_y_degrees).abs() <= 1e-5);
        assert!((actual.near - expected.camera.near).abs() <= 1e-5);
        assert!((actual.far - expected.camera.far).abs() <= 1e-5);
        assert!(
            matrix_delta(actual.view(), expected.view) <= 1e-5,
            "{id} 视图矩阵差 {}",
            matrix_delta(actual.view(), expected.view)
        );
        assert!(
            matrix_delta(actual.projection(), expected.projection) <= 1e-5,
            "{id} 投影矩阵差 {}",
            matrix_delta(actual.projection(), expected.projection)
        );
    }

    // 再次保存字节一致（确定性写盘与浮点往返）。
    let before = fs::read(&scene).unwrap();
    save(&mut second);
    let after = fs::read(&scene).unwrap();
    assert_eq!(before, after, "重开后原样保存应逐字节一致");
}

#[test]
fn legacy_scene_defaults_and_raw_config_are_preserved() {
    let dir = TestDir::acquire("p5-legacy");
    let scene = write_project(
        dir.path(),
        r#"[{"id": "cam-old", "position": [1.0, 2.0, 4.0], "target": [0.0, 0.0, 0.0], "fov_y": 50.0}]"#,
        r#""cam-old""#,
    );
    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(1280, 720).unwrap();
    open(&mut session, &scene).expect("旧场景应兼容打开");
    assert_eq!(session.active_camera(), Some("cam-old"));
    assert_eq!(session.default_camera_id().as_deref(), Some("cam-old"));
    assert_eq!(session.output_aspect(), None);
    assert_eq!(session.observe_mode(), CameraMode::Free);
    let config = session.camera_config().unwrap();
    let preset = config.get("cam-old").unwrap();
    assert_eq!(preset.mode, CameraMode::Free);
    assert_eq!(preset.aspect, None);
    assert_eq!(preset.near, None);
    assert_eq!(preset.far, None);
    assert_eq!(preset.rotation, None);
    let camera = *session.camera();
    assert!(vec3_delta(camera.position.to_array(), [1.0, 2.0, 4.0]) <= 1e-5);
    assert!((camera.target - Vec3::ZERO).length() <= 1e-5);
    assert!((camera.fov_y_degrees - 50.0).abs() <= 1e-5);
    assert!((camera.aspect - 16.0 / 9.0).abs() <= 1e-5);
    assert!(camera.near > 0.0 && camera.far > camera.near);
    let expected_view = Mat4::look_at_rh(Vec3::new(1.0, 2.0, 4.0), Vec3::ZERO, Vec3::Y);
    assert!(matrix_delta(camera.view(), expected_view) <= 1e-5);
    let expected_projection = Mat4::perspective_rh(
        camera.fov_y_degrees.to_radians(),
        camera.aspect,
        camera.near,
        camera.far,
    );
    assert!(matrix_delta(camera.projection(), expected_projection) <= 1e-5);

    // 旧场景不改机位时保存：作者 cameras/default_camera 原样写回，不追加新字段。
    save(&mut session);
    let raw: Value = serde_json::from_str(&fs::read_to_string(&scene).unwrap()).unwrap();
    let entry = raw["cameras"][0].as_object().unwrap();
    let mut keys: Vec<&str> = entry.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["fov_y", "id", "position", "target"]);
    assert_eq!(raw["default_camera"], Value::String("cam-old".into()));

    // 没有默认机位的旧场景：按包围盒取景、跟随窗口、无活动机位。
    let no_default = write_variant(
        dir.path(),
        "no-default.json",
        r#"[{"id": "cam-old", "position": [1.0, 2.0, 4.0], "target": [0.0, 0.0, 0.0], "fov_y": 50.0}]"#,
        "null",
    );
    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(800, 600).unwrap();
    open(&mut session, &no_default).expect("无默认机位场景应兼容打开");
    assert_eq!(session.default_camera_id(), None);
    assert_eq!(session.active_camera(), None);
    assert_eq!(session.output_aspect(), None);
    assert_eq!(session.observe_mode(), CameraMode::Free);
    assert!((session.camera().aspect - 4.0 / 3.0).abs() <= 1e-5);
    assert!(session.camera().position.is_finite());
}

#[test]
fn invalid_camera_documents_rejected_without_side_effects() {
    let dir = TestDir::acquire("p5-invalid");
    let (cameras, default) = three_camera_config();
    let scene = write_project(dir.path(), cameras, default);
    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(1280, 720).unwrap();
    open(&mut session, &scene).expect("打开基线场景");
    let before_snapshot = session.snapshot().unwrap();
    let before_history = (session.history().undo_len(), session.history().redo_len());
    let before_document = session.document_path().map(Path::to_path_buf);
    let before_cameras = serde_json::to_string(&session.author().cameras).unwrap();
    let before_default = session.author().default_camera.clone();
    let before_camera = *session.camera();

    let cases: [(&str, &str, &str, &str); 13] = [
        (
            "fov-zero.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":0}]"#,
            "null",
            "FOV",
        ),
        (
            "fov-180.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":180}]"#,
            "null",
            "FOV",
        ),
        (
            "near-zero.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"near":0,"far":10}]"#,
            "null",
            "近裁面",
        ),
        (
            "far-equal.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"near":10,"far":10}]"#,
            "null",
            "远裁面",
        ),
        (
            "near-only.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"near":1}]"#,
            "null",
            "同时提供",
        ),
        (
            "duplicate.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45},{"id":"c","position":[1,1,4],"target":[0,0,0],"fov_y":45}]"#,
            "null",
            "重复",
        ),
        (
            "default-missing.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45}]"#,
            r#""ghost""#,
            "不存在的机位",
        ),
        (
            "bad-aspect.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"aspect":"4:3"}]"#,
            "null",
            "aspect",
        ),
        (
            "bad-mode.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"mode":"pan"}]"#,
            "null",
            "mode",
        ),
        (
            "target-mode-missing.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"mode":"target"}]"#,
            "null",
            "target_object",
        ),
        (
            "zero-rotation.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"rotation":[0,0,0,0]}]"#,
            "null",
            "rotation",
        ),
        (
            "negative-transition.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"transition_secs":-1}]"#,
            "null",
            "transition_secs",
        ),
        (
            "bad-target-object.json",
            r#"[{"id":"c","position":[0,1,4],"target":[0,0,0],"fov_y":45,"target_object":"a b"}]"#,
            "null",
            "target_object",
        ),
    ];
    for (name, cameras, default, expected) in cases {
        let path = write_variant(dir.path(), name, cameras, default);
        let error = open(&mut session, &path).expect_err("非法机位文档应被拒绝");
        let message = format!("{error:#}");
        assert!(
            message.contains(expected),
            "{name} 错误缺少 {expected}: {message}"
        );
        assert_eq!(
            session.snapshot().unwrap(),
            before_snapshot,
            "{name} 不得改变场景"
        );
        assert_eq!(
            (session.history().undo_len(), session.history().redo_len()),
            before_history,
            "{name} 不得改变历史"
        );
        assert_eq!(
            session.document_path().map(Path::to_path_buf),
            before_document,
            "{name} 不得切换文档"
        );
        assert_eq!(
            serde_json::to_string(&session.author().cameras).unwrap(),
            before_cameras,
            "{name} 不得改变作者机位"
        );
        assert_eq!(session.author().default_camera, before_default, "{name}");
        assert_eq!(session.camera(), &before_camera, "{name} 不得改变当前相机");
    }
}

#[test]
fn update_preserves_unknown_fields_and_saved_values_roundtrip() {
    let dir = TestDir::acquire("p5-update");
    let (cameras, default) = three_camera_config();
    let scene = write_project(dir.path(), cameras, default);
    let mut session = EditorSession::new(Mode::Edit);
    session.set_viewport(1280, 720).unwrap();
    open(&mut session, &scene).unwrap();

    let mut turn = session
        .camera_config()
        .unwrap()
        .get("cam-turn")
        .unwrap()
        .clone();
    turn.fov_y = 65.0;
    turn.near = Some(0.3);
    turn.far = Some(150.0);
    turn.aspect = Some(OutputAspect::Portrait9x16);
    turn.mode = CameraMode::Orbit;
    turn.transition_secs = Some(0.25);
    turn.rotation = Some(Quat::from_rotation_y(45.0_f32.to_radians()).to_array());
    let target_point =
        Vec3::from_array(turn.position) + turn.rotation_quat().unwrap() * Vec3::NEG_Z * 5.0;
    turn.target = target_point.to_array();
    session.apply(Command::SetCamera { preset: turn }).unwrap();
    let before = fs::read(&scene).unwrap();
    save(&mut session);
    assert_ne!(fs::read(&scene).unwrap(), before);
    let raw: Value = serde_json::from_str(&fs::read_to_string(&scene).unwrap()).unwrap();
    let entry = &raw["cameras"][2];
    assert_eq!(entry["id"], "cam-turn");
    assert_eq!(entry["future_field"]["keep"], Value::Bool(true));
    assert_eq!(entry["mode"], "orbit");
    assert_eq!(entry["aspect"], "9:16");
    assert!((entry["fov_y"].as_f64().unwrap() - 65.0).abs() < 1e-5);
    assert!((entry["near"].as_f64().unwrap() - 0.3).abs() < 1e-6);
    assert!((entry["far"].as_f64().unwrap() - 150.0).abs() < 1e-5);
    assert_eq!(raw["cameras"].as_array().unwrap().len(), 3);
    assert_eq!(raw["cameras"][0]["id"], "cam-fixed");

    let mut reopened = EditorSession::new(Mode::Edit);
    reopened.set_viewport(1280, 720).unwrap();
    open(&mut reopened, &scene).unwrap();
    let saved = reopened
        .camera_config()
        .unwrap()
        .get("cam-turn")
        .unwrap()
        .clone();
    assert_eq!(saved.mode, CameraMode::Orbit);
    assert_eq!(saved.aspect, Some(OutputAspect::Portrait9x16));
    assert!((saved.fov_y - 65.0).abs() < 1e-5);
    assert_eq!(saved.near, Some(0.3));
    assert_eq!(saved.far, Some(150.0));
    assert_eq!(saved.transition_secs, Some(0.25));
    let angle = saved
        .rotation_quat()
        .unwrap()
        .angle_between(Quat::from_rotation_y(45.0_f32.to_radians()))
        .to_degrees();
    assert!(angle < 0.001, "rotation 角度差 {angle}");
    assert!(
        (Vec3::from_array(saved.target) - target_point).length() < 1e-5,
        "target 往返"
    );
}
