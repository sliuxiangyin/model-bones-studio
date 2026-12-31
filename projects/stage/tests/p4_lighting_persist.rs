//! A44 保存重开：带灯光与环境的工程保存后，在两个独立进程里各重开一次，
//! 核对灯光、环境、HDRI 依赖、作者配置保真与渲染画面，并复测 A31 的往返口径。
//!
//! 父进程写种子工程、用脚本动词改灯光与环境并原地保存；随后把本测试二进制自重执两次
//! （`STAGE_P4_PERSIST_ROUND`=1/2）。每个子进程从磁盘重新打开、渲染一帧并写出报告；
//! 第 1 轮再原地保存一次，第 2 轮打开的正是第 1 轮写出的文档。
//! 运行目录只落在 workspace/tests/stage/P4/unit，结束时整目录删除。

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use glam::Vec3;
use serde_json::{Value, json};
use stage::{
    asset::AssetCache,
    camera::Camera,
    editor::{EditorSession, Mode, parse_script, run_script_with_host},
    environment::resolve_lighting,
    render::{self, RenderOptions, ScenePipeline, SceneResources},
    scene::{EnvLayer, EnvironmentDesc, LightDesc, LightKind, Tonemap, interpret},
    storage::{self, sha256_hex},
};

const ROUND_ENV: &str = "STAGE_P4_PERSIST_ROUND";
const DIR_ENV: &str = "STAGE_P4_PERSIST_DIR";
const TEST_NAME: &str = "lighting_and_environment_survive_two_independent_process_reopens";
const FRAME_WIDTH: u32 = 320;
const FRAME_HEIGHT: u32 = 240;

fn fixture(name: &str) -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P4/assets").join(name)
}

/// 本轮独占的运行目录；Drop 时整目录删除。
struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    fn acquire(label: &str) -> Self {
        let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        root.pop();
        root.pop();
        let path = root
            .join("workspace/tests/stage/P4/unit")
            .join(format!("{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("创建 P4 单测目录");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 一盏按给定字段覆盖默认值的灯。
fn light(id: &str, kind: LightKind, overrides: impl FnOnce(&mut LightDesc)) -> LightDesc {
    let mut light = LightDesc::new(id, kind).expect("灯光 ID 与默认值有效");
    overrides(&mut light);
    light.validate().expect("灯光字段应在合法范围内");
    light
}

/// 写出带灯光、环境与 HDRI 的种子工程，返回场景文件路径。
fn seed_project(dir: &Path) -> PathBuf {
    let assets = dir.join("assets");
    let environment = dir.join("env");
    fs::create_dir_all(&assets).expect("创建资产目录");
    fs::create_dir_all(&environment).expect("创建环境目录");
    fs::copy(fixture("marker_box.glb"), assets.join("marker_box.glb")).expect("复制盒子夹具");
    fs::copy(fixture("glass_pane.glb"), assets.join("glass_pane.glb")).expect("复制玻璃夹具");
    fs::copy(
        fixture("env_studio.hdr"),
        environment.join("env_studio.hdr"),
    )
    .expect("复制环境图");

    let sun = light("sun", LightKind::Directional, |entry| {
        entry.intensity = 3.0;
        entry.direction = [-0.25, -1.0, -0.2];
    });
    let bulb = light("bulb", LightKind::Point, |entry| {
        entry.intensity = 20.0;
        entry.position = [1.5, 2.0, 1.0];
        entry.range = 8.0;
    });
    let lamp = light("lamp", LightKind::Spot, |entry| {
        entry.intensity = 30.0;
        entry.position = [-1.5, 2.5, 1.0];
        entry.direction = [0.3, -1.0, -0.2];
    });
    let environment = EnvironmentDesc {
        hdri: Some("env/env_studio.hdr".into()),
        background: EnvLayer {
            enabled: true,
            intensity: 1.0,
            rotation_deg: 0.0,
        },
        lighting: EnvLayer {
            enabled: true,
            intensity: 1.0,
            rotation_deg: 0.0,
        },
        exposure: 1.5,
        tonemap: Tonemap::Aces,
        daylight: None,
    };
    environment.validate().expect("环境字段应在合法范围内");

    let object = |id: &str, name: &str, asset: &str, z: f32| {
        json!({
            "id": id,
            "name": name,
            "asset": asset,
            "parent": null,
            "translation": [0.0, 0.0, z],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0],
            "visible": true,
            "locked": false
        })
    };
    let document = json!({
        "version": 1,
        "assets": [
            {"id": "box", "path": "assets/marker_box.glb"},
            {"id": "pane", "path": "assets/glass_pane.glb"}
        ],
        "objects": [object("box", "参照盒", "box", 0.0), object("pane", "玻璃", "pane", 0.6)],
        "lights": [sun.to_json(), bulb.to_json(), lamp.to_json()],
        "environment": environment.to_json(),
        "cameras": [{"id": "cam-1", "position": [0.0, 1.8, 5.0], "target": [0.0, 0.5, 0.0], "fov_y": 45.0}],
        "default_camera": "cam-1"
    });
    let scene = dir.join("scene.json");
    fs::write(&scene, serde_json::to_string_pretty(&document).unwrap()).expect("写场景文件");
    scene
}

/// 固定机位与尺寸：与场景文档里的默认机位一致，保证两轮画面可比。
fn render_camera() -> Camera {
    Camera {
        position: Vec3::new(0.0, 1.8, 5.0),
        target: Vec3::new(0.0, 0.5, 0.0),
        up: Vec3::Y,
        fov_y_degrees: 45.0,
        aspect: FRAME_WIDTH as f32 / FRAME_HEIGHT as f32,
        near: 0.1,
        far: 100.0,
    }
}

/// 子进程：重新打开场景、渲染一帧并返回报告字段。
fn child_render(opened: &storage::OpenedScene) -> (String, Value) {
    let config = interpret(&opened.author.lights, &opened.author.environment);
    assert!(config.is_lit(), "保存后的灯光与环境应走光照路径");
    let hdri = opened.hdri.as_ref().expect("环境层启用时应加载 HDRI");
    let context = render::create_context().expect("子进程需要可用的 wgpu 适配器");
    let pipeline = ScenePipeline::new(&context).expect("光照管线应能在本机建立");
    let mut resources = SceneResources::new();
    for asset in &opened.assets {
        resources
            .insert(
                &context,
                &pipeline,
                asset.id.clone(),
                Arc::clone(&asset.data),
            )
            .expect("上传资产失败");
    }
    let snapshot = opened.scene.snapshot().expect("快照");
    let options = RenderOptions {
        lighting: Some(resolve_lighting(&config, Some(Arc::clone(&hdri.data)))),
        ..RenderOptions::default()
    };
    let (frame, stats) = render::render_scene(
        &context,
        &pipeline,
        &resources,
        &snapshot,
        &render_camera(),
        FRAME_WIDTH,
        FRAME_HEIGHT,
        &options,
    )
    .expect("渲染失败");
    let lit = stats.lit.expect("应走光照路径");
    assert_eq!(lit.lights, 3, "sun、lamp、rim 三盏灯应全部参与照明");
    assert_eq!(lit.lights_dropped, 0);
    assert_eq!(lit.shadow_lights, 3);
    assert!(lit.environment, "环境层应参与背景与 IBL");
    (
        sha256_hex(&frame.rgba),
        json!({
            "lights": lit.lights,
            "shadow_lights": lit.shadow_lights,
            "shadow_passes": lit.shadow_passes,
            "environment": lit.environment,
            "samples": lit.samples,
            "blend_draws": lit.blend_draws,
            "mask_draws": lit.mask_draws,
            "opaque_draws": lit.opaque_draws
        }),
    )
}

/// 子进程：从磁盘重开、核对、写报告；第 1 轮额外原地保存一次。
fn child_round(round: &str) {
    let dir = PathBuf::from(env::var(DIR_ENV).expect("子进程需要工程目录"));
    let scene = dir.join("scene.json");
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    let opened = storage::open_scene(&scene, &mut loader).expect("子进程打开场景");
    assert_eq!(opened.missing_count, 0, "资产不应缺失");
    assert!(
        opened.lighting_ignored.is_empty(),
        "灯光与环境应全部可解释：{:?}",
        opened.lighting_ignored
    );
    let hdri_relative =
        storage::slash_path(&opened.hdri.as_ref().expect("应加载 HDRI").relative_path);
    assert_eq!(hdri_relative, "env/env_studio.hdr");

    let (frame_sha256, lit) = child_render(&opened);

    let mut session = EditorSession::new(Mode::Edit);
    stage::persist::open_scene_file(&mut session, &scene, &mut loader).expect("子进程打开到会话");
    assert!(session.selection().is_empty(), "打开后选择必须为空");
    assert_eq!(
        (session.history().undo_len(), session.history().redo_len()),
        (0, 0),
        "打开后历史必须为空"
    );
    let order: Vec<String> = session
        .scene()
        .instance_order()
        .iter()
        .map(|id| id.as_str().to_string())
        .collect();
    assert_eq!(order, vec!["box", "pane"], "A31：对象顺序保真");
    let camera = session.camera();
    let (position, target, fov) = (camera.position, camera.target, camera.fov_y_degrees);
    assert!(
        position.distance(Vec3::new(0.0, 1.8, 5.0)) <= 1e-5,
        "A31：默认机位位置"
    );
    assert!(
        target.distance(Vec3::new(0.0, 0.5, 0.0)) <= 1e-5,
        "A31：默认机位目标"
    );
    assert!((fov - 45.0).abs() <= 1e-5, "A31：默认机位 FOV");

    let mut save_stable = Value::Null;
    if round == "1" {
        let report =
            stage::persist::save_scene_file(&mut session, None, None).expect("第 1 轮原地保存");
        let stable =
            report.outcome.sha256_before.as_deref() == Some(report.outcome.sha256_after.as_str());
        assert!(stable, "二次保存应字节级稳定");
        save_stable = json!(stable);
    }
    let document_sha256 = sha256_hex(&fs::read(&scene).expect("读场景文件"));
    let report = json!({
        "round": round,
        "document_sha256": document_sha256,
        "frame_sha256": frame_sha256,
        "save_stable": save_stable,
        "lights": opened.author.lights,
        "environment": opened.author.environment,
        "cameras": opened.author.cameras,
        "default_camera": opened.author.default_camera,
        "lighting_ignored": opened.lighting_ignored,
        "hdri_relative": hdri_relative,
        "object_order": order,
        "camera": {"position": [position.x, position.y, position.z], "target": [target.x, target.y, target.z], "fov_y": fov},
        "lit": lit
    });
    fs::write(
        dir.join(format!("round{round}.json")),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .expect("写子进程报告");
}

#[test]
fn lighting_and_environment_survive_two_independent_process_reopens() {
    if let Ok(round) = env::var(ROUND_ENV) {
        child_round(&round);
        return;
    }
    let dir = ScratchDir::acquire("a44-persist");
    let scene = seed_project(dir.path());

    let mut session = EditorSession::new(Mode::Edit);
    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    stage::persist::open_scene_file(&mut session, &scene, &mut loader).expect("打开种子工程");
    assert!(session.lighting_config().is_lit(), "种子工程应走光照路径");

    let script = r#"note A44-父进程编辑灯光与环境
light-set id=sun kind=directional intensity=4.0 direction=-0.25,-1.0,-0.2 color=1.0,0.95,0.9 cast_shadow=true
light-add id=rim kind=spot position=1.5,2.5,1.0 direction=-0.3,-1.0,-0.2 intensity=25.0 inner_angle_deg=20.0 outer_angle_deg=35.0 range=8.0
light-remove id=bulb
env-set hdri=env/env_studio.hdr background=true,1.5,30 lighting=true,1.0,0 exposure=1.25 tonemap=reinhard
assert-history 4 0
snapshot"#;
    let lines = parse_script(script).expect("脚本可解析");
    let mut host = stage::persist::FileHost;
    let outcomes = run_script_with_host(
        &mut session,
        &lines,
        &mut loader,
        (FRAME_WIDTH, FRAME_HEIGHT),
        &mut host,
    );
    for outcome in &outcomes {
        assert!(
            outcome.ok,
            "第 {} 行「{}」未达预期：{}",
            outcome.line, outcome.source, outcome.detail
        );
    }

    let report = stage::persist::save_scene_file(&mut session, None, None).expect("原地保存");
    let parent_sha = report.outcome.sha256_after.clone();
    let expected_lights = session.author().lights.clone();
    let expected_environment = session.author().environment.clone();

    let exe = env::current_exe().expect("取测试二进制路径");
    let mut reports = Vec::new();
    for round in ["1", "2"] {
        let output = Command::new(&exe)
            .args(["--exact", TEST_NAME, "--nocapture", "--test-threads=1"])
            .env(ROUND_ENV, round)
            .env(DIR_ENV, dir.path())
            .output()
            .unwrap_or_else(|error| panic!("启动第 {round} 轮子进程失败：{error}"));
        assert!(
            output.status.success(),
            "第 {round} 轮子进程失败：\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let text = fs::read_to_string(dir.path().join(format!("round{round}.json")))
            .unwrap_or_else(|error| panic!("读第 {round} 轮报告失败：{error}"));
        reports.push(serde_json::from_str::<Value>(&text).expect("子进程报告 JSON"));
    }

    let (first, second) = (&reports[0], &reports[1]);
    println!(
        "A44 两轮重开：文档 {} / {}，画面 {} / {}，光照 {}",
        first["document_sha256"],
        second["document_sha256"],
        first["frame_sha256"],
        second["frame_sha256"],
        first["lit"]
    );
    assert_eq!(
        first["document_sha256"], parent_sha,
        "第 1 轮文档应与父进程保存结果一致"
    );
    assert_eq!(
        second["document_sha256"], parent_sha,
        "第 2 轮文档应与第 1 轮写出的文档一致"
    );
    assert_eq!(first["save_stable"], json!(true));
    assert_eq!(
        first["frame_sha256"], second["frame_sha256"],
        "两轮独立进程重开后的画面应逐字节一致"
    );
    for (round, report) in [("1", first), ("2", second)] {
        assert_eq!(
            report["lights"], expected_lights,
            "第 {round} 轮灯光应与保存结果一致"
        );
        assert_eq!(
            report["environment"], expected_environment,
            "第 {round} 轮环境应与保存结果一致"
        );
        assert_eq!(report["hdri_relative"], json!("env/env_studio.hdr"));
        assert_eq!(report["lighting_ignored"], json!([]));
        assert_eq!(report["object_order"], json!(["box", "pane"]));
        assert_eq!(report["default_camera"], json!("cam-1"));
        assert_eq!(
            report["lit"]["lights"],
            json!(3),
            "第 {round} 轮应渲染 3 盏灯"
        );
    }
}

#[test]
fn uninterpreted_lighting_and_environment_are_preserved_and_keep_the_p1_path() {
    let dir = ScratchDir::acquire("a44-compat");
    let assets = dir.path().join("assets");
    fs::create_dir_all(&assets).expect("创建资产目录");
    fs::copy(fixture("marker_box.glb"), assets.join("marker_box.glb")).expect("复制夹具");
    let scene = dir.path().join("scene.json");
    let document = json!({
        "version": 1,
        "assets": [{"id": "box", "path": "assets/marker_box.glb"}],
        "objects": [{
            "id": "box",
            "name": "参照盒",
            "asset": "box",
            "parent": null,
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0],
            "visible": true,
            "locked": false
        }],
        "lights": [{"id": "key", "type": "directional", "intensity": 1.5}],
        "environment": {"ambient": 0.25, "sky": "dusk"},
        "cameras": [],
        "default_camera": null
    });
    fs::write(&scene, serde_json::to_string_pretty(&document).unwrap()).expect("写场景文件");

    let mut cache = AssetCache::new();
    let mut loader = |path: &Path| cache.load(path);
    let opened = storage::open_scene(&scene, &mut loader).expect("打开 P3 风格工程");
    assert!(opened.hdri.is_none(), "未解释的环境不加载 HDRI");
    assert_eq!(
        opened.lighting_ignored.len(),
        2,
        "灯光与环境各一条未解释记录：{:?}",
        opened.lighting_ignored
    );
    assert!(
        !interpret(&opened.author.lights, &opened.author.environment).is_lit(),
        "未解释配置不能让渲染切到光照路径"
    );

    let mut session = EditorSession::new(Mode::Edit);
    stage::persist::open_scene_file(&mut session, &scene, &mut loader).expect("打开到会话");
    stage::persist::save_scene_file(&mut session, None, None).expect("原地保存");
    let saved: Value = serde_json::from_str(&fs::read_to_string(&scene).unwrap()).unwrap();
    assert_eq!(
        saved["lights"], document["lights"],
        "未解释灯光必须原样写回"
    );
    assert_eq!(
        saved["environment"], document["environment"],
        "未解释环境必须原样写回"
    );
}
