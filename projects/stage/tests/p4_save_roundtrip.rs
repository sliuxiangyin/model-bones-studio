//! 保存回读回归：界面改灯、改环境并新增灯之后，原地保存必须成功，重开后灯光与
//! 环境必须逐项相等；写盘文本必须逐位回读成同一份文档。
//!
//! 覆盖的写法与界面取证种子一致：作者配置里既有界面改写过的条目（显式全字段），
//! 也有原样保留的条目（含整数写法与单精度不可精确表示的小数）；新增灯的位置取自
//! 场景包围球。默认解析器下这类数值写盘后可能与内存值相差一个最小精度，启用
//! serde_json 的 `float_roundtrip` 特性后必须逐位相等，回读校验因此可以恢复严格比较。
//!
//! 夹具来自 workspace/tests/stage/P4/assets（由 projects/stage/tools/make_p4_fixtures.py
//! 生成）。测试只在 workspace/tests/stage/P4/unit 下按进程号独占的目录里写盘，结束时
//! 整目录删除。

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Value, json};
use stage::{
    asset::{AssetCache, AssetData},
    editor::{Command, EditorSession, Mode},
    persist,
    scene::{LightDesc, LightKind, ShadowBiasMode, interpret_environment, interpret_light},
    storage::{
        AssetDocument, ObjectDocument, SceneDocument, document_to_json, parse_document_text,
        save_document,
    },
};

const SEED: &str = r#"{"version":1,"assets":[{"id":"box","path":"assets/marker_box.glb"},{"id":"pane","path":"assets/glass_pane.glb"}],"objects":[{"id":"box","name":"参照盒","asset":"box","parent":null,"translation":[0,0,0],"rotation":[0,0,0,1],"scale":[1,1,1],"visible":true,"locked":false},{"id":"pane","name":"玻璃","asset":"pane","parent":null,"translation":[0,0,0.6],"rotation":[0,0,0,1],"scale":[1,1,1],"visible":true,"locked":false}],"lights":[{"id":"sun","kind":"directional","color":[1,0.95,0.9],"intensity":4,"enabled":true,"cast_shadow":true,"position":[0,0,0],"direction":[-0.25,-1,-0.2],"range":10,"inner_angle_deg":20,"outer_angle_deg":35,"shadow_bias":0.002,"shadow_normal_bias":0.02},{"id":"fill","kind":"point","color":[1,1,1],"intensity":12,"enabled":true,"cast_shadow":false,"position":[-1,1.5,-1],"direction":[0,-1,0],"range":6,"inner_angle_deg":20,"outer_angle_deg":35,"shadow_bias":0.002,"shadow_normal_bias":0.02}],"environment":{"hdri":"env/env_studio.hdr","background":{"enabled":false,"intensity":1,"rotation_deg":0},"lighting":{"enabled":true,"intensity":1,"rotation_deg":0},"exposure":1,"tonemap":"none"},"cameras":[{"id":"cam-1","position":[0,1.8,5],"target":[0,0.5,0],"fov_y":45}],"default_camera":"cam-1"}"#;

fn fixture(name: &str) -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P4/assets").join(name)
}

fn scratch(name: &str) -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    let dir = root
        .join("workspace/tests/stage/P4/unit")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("创建测试目录");
    dir
}

fn object(id: &str, name: &str, asset: &str, z: f32) -> ObjectDocument {
    ObjectDocument {
        id: id.into(),
        name: name.into(),
        asset: Some(asset.into()),
        parent: None,
        translation: [0.0, 0.0, z],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0, 1.0, 1.0],
        visible: true,
        locked: false,
    }
}

/// 种子里的资产表与对象表，灯光字段由调用方给。
fn document_with_lights(lights: Value) -> SceneDocument {
    let seed: Value = serde_json::from_str(SEED).expect("种子");
    SceneDocument {
        version: 1,
        assets: vec![
            AssetDocument {
                id: "box".into(),
                path: "assets/marker_box.glb".into(),
            },
            AssetDocument {
                id: "pane".into(),
                path: "assets/glass_pane.glb".into(),
            },
        ],
        objects: vec![
            object("box", "参照盒", "box", 0.0),
            object("pane", "玻璃", "pane", 0.6),
        ],
        lights,
        environment: seed["environment"].clone(),
        cameras: seed["cameras"].clone(),
        default_camera: seed["default_camera"].clone(),
    }
}

/// 界面三步改动的等价文档：关闭 sun、启用背景、新增点光（位置取自包围球）。
fn edited_document() -> SceneDocument {
    let seed: Value = serde_json::from_str(SEED).expect("种子");
    let raw_lights = seed["lights"].clone();
    let raw_environment = seed["environment"].clone();

    let mut sun = interpret_light(&raw_lights[0]).expect("sun 可解释");
    sun.enabled = false;
    let fill = raw_lights[1].clone();
    let mut added = LightDesc::new("point-1", LightKind::Point).expect("默认点光");
    added.position = [0.0, 1.8003905, 0.22500001];
    let mut environment = interpret_environment(&raw_environment).expect("环境可解释");
    environment.background.enabled = true;

    SceneDocument {
        version: 1,
        assets: vec![
            AssetDocument {
                id: "box".into(),
                path: "assets/marker_box.glb".into(),
            },
            AssetDocument {
                id: "pane".into(),
                path: "assets/glass_pane.glb".into(),
            },
        ],
        objects: vec![
            object("box", "参照盒", "box", 0.0),
            object("pane", "玻璃", "pane", 0.6),
        ],
        lights: Value::Array(vec![sun.to_json(), fill, added.to_json()]),
        environment: environment.to_json(),
        cameras: seed["cameras"].clone(),
        default_camera: seed["default_camera"].clone(),
    }
}

#[test]
fn edited_document_reads_back_strictly() {
    let document = edited_document();
    let text = document_to_json(&document).expect("序列化");
    let parsed = parse_document_text(&text).expect("解析");
    assert_eq!(parsed, document, "写盘文本必须逐位回读成同一份文档");
}

/// 零附近、次正规数与极端量级：写盘文本必须逐位回读，回读校验没有任何容差。
#[test]
fn zero_vicinity_and_extreme_floats_read_back_strictly() {
    let values = [
        0.0,
        -0.0,
        f64::MIN_POSITIVE,
        5e-324,
        1e-320,
        -1e-320,
        1.8003904819488525,
        1.8003904819488523,
        0.1 + 0.2,
        1.0 / 3.0,
        9007199254740992.0,
        f64::MAX,
        f64::MIN,
    ];
    let lights: Vec<Value> = values
        .iter()
        .enumerate()
        .map(|(index, value)| json!({"id": format!("l{index}"), "position": [value, 0.0, 0.0]}))
        .collect();
    let document = document_with_lights(Value::Array(lights));
    let text = document_to_json(&document).expect("序列化");
    let parsed = parse_document_text(&text).expect("解析");
    assert_eq!(parsed, document, "零附近与极端浮点必须逐位回读");
    for (index, value) in values.iter().enumerate() {
        let read = parsed.lights[index]["position"][0]
            .as_f64()
            .expect("回读数值");
        assert_eq!(read.to_bits(), value.to_bits(), "第 {index} 项必须逐位相同");
    }
}

/// 一个最小精度的差异也必须判为不同：0 与最小正数、原始缺陷值与它的错误回读值。
#[test]
fn a_single_ulp_difference_is_not_equal() {
    let zero = document_with_lights(json!([{"id": "l", "position": [0.0, 0.0, 0.0]}]));
    let tiny =
        document_with_lights(json!([{"id": "l", "position": [f64::MIN_POSITIVE, 0.0, 0.0]}]));
    assert_ne!(zero, tiny, "0 与最小正数必须判为不同文档");

    let exact =
        document_with_lights(json!([{"id": "l", "position": [1.8003904819488525, 0.0, 0.0]}]));
    let drifted =
        document_with_lights(json!([{"id": "l", "position": [1.8003904819488523, 0.0, 0.0]}]));
    assert_ne!(exact, drifted, "相差一个最小精度也必须判为不同文档");

    for document in [&zero, &tiny, &exact, &drifted] {
        let text = document_to_json(document).expect("序列化");
        assert_eq!(
            &parse_document_text(&text).expect("解析"),
            document,
            "每份文档都必须原样读回自己的值"
        );
    }
}

/// 重复保存：同一份文档连续原地保存都必须通过回读校验且字节与摘要不变；
/// 重开后再保存一次仍然逐字节相同，说明回读没有引入任何漂移。
#[test]
fn repeated_saves_stay_byte_identical() {
    let root = scratch("repeat-save");
    let scene = root.join("scene.json");
    let document = edited_document();

    let first = save_document(&scene, &document).expect("首次保存");
    assert!(first.temp_checked, "首次保存必须执行临时文件回读校验");
    let first_bytes = fs::read(&scene).expect("读回首次写盘");
    assert_eq!(first.bytes, first_bytes.len());

    for round in 0..3 {
        let outcome = save_document(&scene, &document).expect("重复保存");
        assert!(outcome.temp_checked, "第 {round} 次保存必须执行回读校验");
        assert_eq!(
            outcome.sha256_after, first.sha256_after,
            "第 {round} 次摘要"
        );
        assert_eq!(
            fs::read(&scene).expect("读回"),
            first_bytes,
            "第 {round} 次写盘字节必须与首次相同"
        );
    }

    let reopened =
        parse_document_text(&String::from_utf8(first_bytes.clone()).expect("UTF-8")).expect("解析");
    assert_eq!(reopened, document, "重开文档必须与内存文档严格相等");
    let again = save_document(&scene, &reopened).expect("重开后保存");
    assert_eq!(again.sha256_after, first.sha256_after, "重开后保存摘要");
    assert_eq!(
        fs::read(&scene).expect("读回"),
        first_bytes,
        "重开后写盘字节"
    );

    let _ = fs::remove_dir_all(&root);
}

/// 走真实会话与真实保存入口：界面三步改动后原地保存必须成功，重开后灯光与环境
/// 必须逐项相等（单精度层面），写盘文档必须反映三步改动。
#[test]
fn in_place_save_then_reopen_keeps_ui_light_edits() {
    let root = scratch("ui-save");
    fs::create_dir_all(root.join("assets")).expect("assets 目录");
    fs::create_dir_all(root.join("env")).expect("env 目录");
    fs::copy(
        fixture("marker_box.glb"),
        root.join("assets/marker_box.glb"),
    )
    .expect("复制盒");
    fs::copy(
        fixture("glass_pane.glb"),
        root.join("assets/glass_pane.glb"),
    )
    .expect("复制玻璃");
    fs::copy(fixture("env_studio.hdr"), root.join("env/env_studio.hdr")).expect("复制 HDRI");
    let scene = root.join("scene.json");
    fs::write(&scene, SEED).expect("写种子");

    let mut session = EditorSession::new(Mode::Edit);
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| -> anyhow::Result<Arc<AssetData>> { cache.load(path) };
    persist::open_scene_file(&mut session, &scene, &mut loader).expect("打开种子");

    let mut sun = session
        .lighting_config()
        .lights
        .into_iter()
        .find(|light| light.id == "sun")
        .expect("种子含 sun");
    sun.enabled = false;
    session
        .apply(Command::SetLight {
            id: "sun".into(),
            light: sun,
        })
        .expect("关闭 sun");

    let mut environment = session.lighting_config().environment.expect("环境可解释");
    environment.background.enabled = true;
    session
        .apply(Command::SetEnvironment { environment })
        .expect("启用背景");

    let bounds = session.scene().bounds();
    let center = bounds.center();
    let radius = bounds.radius().max(0.5);
    let mut added = LightDesc::new("point-1", LightKind::Point).expect("默认点光");
    added.position = [center.x, center.y + radius + 1.0, center.z];
    session
        .apply(Command::AddLight { light: added })
        .expect("新增点光");

    let before = session.lighting_config();
    let report = persist::save_scene_file(&mut session, None, None).expect("原地保存");
    assert!(report.outcome.temp_checked, "临时文件回读校验必须执行");

    let saved: Value = serde_json::from_str(&fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(saved["lights"][0]["enabled"], Value::Bool(false));
    assert_eq!(
        saved["environment"]["background"]["enabled"],
        Value::Bool(true)
    );
    assert_eq!(saved["lights"].as_array().unwrap().len(), 3);
    assert_eq!(
        saved["lights"][2]["shadow_bias_mode"],
        Value::String("linear".into()),
        "新默认灯序列化必须写入线性模式标记，避免重开误切旧语义"
    );

    let mut reopened = EditorSession::new(Mode::Edit);
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| -> anyhow::Result<Arc<AssetData>> { cache.load(path) };
    persist::open_scene_file(&mut reopened, &scene, &mut loader).expect("重开写盘结果");
    assert_eq!(
        reopened.lighting_config(),
        before,
        "重开后灯光与环境必须逐项相等"
    );
    let reopened_point = reopened
        .lighting_config()
        .lights
        .into_iter()
        .find(|light| light.id == "point-1")
        .expect("重开后应保留新默认点光");
    assert_eq!(
        reopened_point.shadow_bias_mode,
        ShadowBiasMode::Linear,
        "新默认灯编辑保存重开后必须保持线性模式"
    );

    let _ = fs::remove_dir_all(&root);
}

/// 缺省阴影字段的新灯经界面编辑、保存、重开：序列化显式写出全部字段，并附带
/// `shadow_bias_mode=linear` 标记，重开时不得因自动补出的 `shadow_bias` 字段误切旧
/// NDC 语义。默认数值必须保持当前线性模式默认（0.0001 / 0.001）。
#[test]
fn omitted_shadow_fields_keep_linear_mode_after_edit_save_reopen() {
    let root = scratch("omitted-shadow");
    fs::create_dir_all(root.join("assets")).expect("assets 目录");
    fs::create_dir_all(root.join("env")).expect("env 目录");
    fs::copy(
        fixture("marker_box.glb"),
        root.join("assets/marker_box.glb"),
    )
    .expect("复制盒");
    fs::copy(
        fixture("glass_pane.glb"),
        root.join("assets/glass_pane.glb"),
    )
    .expect("复制玻璃");
    fs::copy(fixture("env_studio.hdr"), root.join("env/env_studio.hdr")).expect("复制 HDRI");
    let scene = root.join("scene.json");
    let omitted_light = json!({
        "id": "sun",
        "kind": "directional",
        "color": [1.0, 0.95, 0.9],
        "intensity": 4.0,
        "enabled": true,
        "cast_shadow": true,
        "position": [0.0, 0.0, 0.0],
        "direction": [-0.25, -1.0, -0.2],
        "range": 10.0,
        "inner_angle_deg": 20.0,
        "outer_angle_deg": 35.0
    });
    let document = document_with_lights(json!([omitted_light]));
    assert!(
        document.lights[0].get("shadow_bias").is_none(),
        "种子灯不得含显式 shadow_bias"
    );
    let text = document_to_json(&document).expect("序列化种子");
    fs::write(&scene, text).expect("写种子");

    let mut session = EditorSession::new(Mode::Edit);
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| -> anyhow::Result<Arc<AssetData>> { cache.load(path) };
    persist::open_scene_file(&mut session, &scene, &mut loader).expect("打开缺省阴影字段场景");

    let mut sun = session
        .lighting_config()
        .lights
        .into_iter()
        .find(|light| light.id == "sun")
        .expect("场景含 sun");
    assert_eq!(
        sun.shadow_bias_mode,
        ShadowBiasMode::Linear,
        "缺省阴影字段必须按当前线性模式解释"
    );
    assert_eq!(sun.shadow_bias, 0.0001, "缺省 bias 必须是当前默认");
    assert_eq!(
        sun.shadow_normal_bias, 0.001,
        "缺省 normal bias 必须是当前默认"
    );

    sun.enabled = false;
    session
        .apply(Command::SetLight {
            id: "sun".into(),
            light: sun,
        })
        .expect("界面编辑缺省灯");
    let report = persist::save_scene_file(&mut session, None, None).expect("保存缺省灯场景");
    assert!(report.outcome.temp_checked, "临时文件回读校验必须执行");

    let saved: Value = serde_json::from_str(&fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(saved["lights"][0]["enabled"], Value::Bool(false));
    assert_eq!(
        saved["lights"][0]["shadow_bias_mode"],
        Value::String("linear".into()),
        "缺省灯序列化必须写入线性模式标记"
    );
    let saved_bias = saved["lights"][0]["shadow_bias"]
        .as_f64()
        .expect("保存结果写出数值 shadow_bias");
    assert!(
        (saved_bias - f64::from(0.0001_f32)).abs() < 1e-9,
        "保存结果必须保留当前默认 bias 数值，收到 {saved_bias}"
    );

    let mut reopened = EditorSession::new(Mode::Edit);
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| -> anyhow::Result<Arc<AssetData>> { cache.load(path) };
    persist::open_scene_file(&mut reopened, &scene, &mut loader).expect("重开缺省灯场景");
    let reopened_sun = reopened
        .lighting_config()
        .lights
        .into_iter()
        .find(|light| light.id == "sun")
        .expect("重开后应保留 sun");
    assert!(!reopened_sun.enabled, "界面编辑必须保留");
    assert_eq!(
        reopened_sun.shadow_bias_mode,
        ShadowBiasMode::Linear,
        "重开后必须保持线性模式"
    );
    assert_eq!(
        reopened_sun.shadow_bias, 0.0001,
        "重开后缺省 bias 仍为当前默认"
    );
    assert_eq!(
        reopened_sun.shadow_normal_bias, 0.001,
        "重开后缺省 normal bias 仍为当前默认"
    );

    let _ = fs::remove_dir_all(&root);
}
