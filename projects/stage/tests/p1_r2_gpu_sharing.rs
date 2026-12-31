//! P1 R2 回归：同一已解码资源跨资产 ID 复用 GPU 上传，独立副本不合并。
//!
//! 本文件需要可用的 wgpu 适配器（与离屏验收相同的 GPU 路径），
//! 运行目录在 workspace/tests/stage/P1/unit 下独占创建并只清理本轮登记的文件。

mod support;

use std::{fs, process::Command, sync::Arc};

use glam::Vec3;
use stage::{
    asset::AssetCache,
    camera::{default_view_direction, frame_bounds},
    render::{self, CLEAR_COLOR, RenderOptions, ScenePipeline, SceneResources},
    scene::{AssetId, InstanceId, Scene, Transform, instance},
};
use support::{TestRunDir, write_pair_glb};

fn png_fixture() -> Vec<u8> {
    stage::image_io::encode_png(
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64, 255, 255, 0, 255,
        ],
    )
    .expect("编码夹具 PNG 失败")
}

fn background_bytes() -> [u8; 4] {
    stage::image_io::unorm8(CLEAR_COLOR)
}

fn non_background_pixels(frame: &render::Frame) -> usize {
    let background = background_bytes();
    frame
        .rgba
        .chunks_exact(4)
        .filter(|pixel| *pixel != background.as_slice())
        .count()
}

#[test]
fn same_resource_two_ids_share_gpu_and_independent_copy_does_not_merge() {
    let run = TestRunDir::acquire("r2-gpu-share");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();

    let mut cache = AssetCache::new();
    let data = cache.load(&path).unwrap();
    let copy = run.file("copy.glb");
    write_pair_glb(&copy, &png_fixture()).unwrap();
    let copy_data = cache.load(&copy).unwrap();
    assert!(
        !Arc::ptr_eq(&data, &copy_data),
        "不同路径的独立副本不得命中同一解码对象"
    );

    let context = render::create_context().expect("本测试需要可用的 wgpu 适配器");
    let pipeline = ScenePipeline::new(&context).unwrap();
    let mut resources = SceneResources::new();
    let alpha = AssetId::new("alpha").unwrap();
    let beta = AssetId::new("beta").unwrap();
    resources
        .insert(&context, &pipeline, alpha.clone(), Arc::clone(&data))
        .unwrap();
    resources
        .insert(&context, &pipeline, beta.clone(), Arc::clone(&data))
        .unwrap();

    let shared = resources.gpu_stats();
    assert_eq!(shared.logical_assets, 2, "两个资产 ID 都计入逻辑引用");
    assert_eq!(shared.physical_assets, 1, "同一已解码资源只上传一次");
    assert_eq!(shared.vertex_buffers, 2, "夹具一个网格两个图元");
    assert_eq!(shared.index_buffers, 1, "夹具只有一个索引图元");
    assert_eq!(shared.textures, 1);
    assert_eq!(shared.vertices, 6);
    assert_eq!(shared.indices, 3);
    assert_eq!(shared.texture_bytes, 16);

    // 同一资源两个逻辑 ID：两个实例共享物理分配，移除一个后另一个仍可绘制。
    let mut scene = Scene::new();
    scene.register_asset(alpha.clone(), data.bounds).unwrap();
    scene.register_asset(beta.clone(), data.bounds).unwrap();
    scene
        .add_instance(
            instance(
                "first",
                "alpha",
                Transform::from_translation(Vec3::new(-4.0, 0.0, 0.0)),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    scene
        .add_instance(
            instance(
                "second",
                "beta",
                Transform::from_translation(Vec3::new(4.0, 0.0, 0.0)),
                None,
            )
            .unwrap(),
        )
        .unwrap();
    let width = 64u32;
    let height = 36u32;
    let aspect = width as f32 / height as f32;
    let snapshot = scene.snapshot().unwrap();
    let camera = frame_bounds(&snapshot.bounds, aspect, 45.0, default_view_direction());
    let (frame_before, stats_before) = render::render_scene(
        &context,
        &pipeline,
        &resources,
        &snapshot,
        &camera,
        width,
        height,
        &RenderOptions::default(),
    )
    .unwrap();
    assert_eq!(stats_before.visible_instances, 2);
    assert_eq!(stats_before.draw_calls, 4, "两个实例各两个图元");
    assert!(non_background_pixels(&frame_before) > 0);

    let second_world = snapshot
        .instances
        .iter()
        .find(|entry| entry.id.as_str() == "second")
        .expect("快照应包含 second")
        .world;
    scene
        .remove_instance(&InstanceId::new("first").unwrap())
        .unwrap();
    let remaining = scene.snapshot().unwrap();
    assert_eq!(remaining.instances.len(), 1);
    assert_eq!(remaining.instances[0].id.as_str(), "second");
    assert_eq!(
        remaining.instances[0].world, second_world,
        "另一把实例位置不变"
    );
    let camera_after = frame_bounds(&remaining.bounds, aspect, 45.0, default_view_direction());
    let (frame_after, stats_after) = render::render_scene(
        &context,
        &pipeline,
        &resources,
        &remaining,
        &camera_after,
        width,
        height,
        &RenderOptions::default(),
    )
    .unwrap();
    assert_eq!(stats_after.visible_instances, 1);
    assert_eq!(stats_after.draw_calls, 2);
    assert!(
        non_background_pixels(&frame_after) > 0,
        "移除一个实例后，另一个 ID 仍引用共享 GPU 资源并可绘制"
    );

    // 不同路径的独立副本即使字节相同也必须单独分配。
    resources
        .insert(
            &context,
            &pipeline,
            AssetId::new("gamma").unwrap(),
            copy_data,
        )
        .unwrap();
    let copied = resources.gpu_stats();
    assert_eq!(copied.logical_assets, 3);
    assert_eq!(copied.physical_assets, 2, "独立副本不得按内容合并");
    assert_eq!(copied.vertex_buffers, 4);
    assert_eq!(copied.index_buffers, 2);
    assert_eq!(copied.textures, 2);
    assert_eq!(copied.vertices, 12);
    assert_eq!(copied.indices, 6);
    assert_eq!(copied.texture_bytes, 32);
}

#[test]
fn cli_scene_reports_logical_and_physical_gpu_assets() {
    let run = TestRunDir::acquire("r2-gpu-cli");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();
    let output = run.file("share.png");
    let report = run.file("share.json");

    let result = Command::new(env!("CARGO_BIN_EXE_stage"))
        .args([
            "--headless",
            "--size",
            "64x36",
            "--asset",
            &format!("alpha={}", path.display()),
            "--asset",
            &format!("beta={}", path.display()),
            "--instance",
            "first=alpha",
            "--instance",
            "second=beta",
            "--output",
            &output.display().to_string(),
            "--report",
            &report.display().to_string(),
        ])
        .output()
        .expect("启动 stage 二进制失败");
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    let bytes = fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "应写出 PNG");
    let json = fs::read_to_string(&report).unwrap();
    assert!(json.contains("\"logical_assets\":2"), "{json}");
    assert!(json.contains("\"physical_assets\":1"), "{json}");
    assert!(json.contains("\"vertex_buffers\":2"), "{json}");
    assert!(json.contains("\"index_buffers\":1"), "{json}");
    assert!(json.contains("\"textures\":1"), "{json}");
}

fn run_scene_cli(
    asset: &std::path::Path,
    extra: &[&str],
    output: &std::path::Path,
    report: &std::path::Path,
) -> std::process::Output {
    let asset_arg = format!("alpha={}", asset.display());
    Command::new(env!("CARGO_BIN_EXE_stage"))
        .args([
            "--headless",
            "--size",
            "32x18",
            "--asset",
            &asset_arg,
            "--instance",
            "obj=alpha",
            "--output",
        ])
        .arg(output)
        .arg("--report")
        .arg(report)
        .args(extra)
        .output()
        .expect("启动 stage 二进制失败")
}

fn dot_entries(directory: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.'))
        .collect();
    names.sort();
    names
}

#[test]
fn cli_scene_outputs_commit_together_and_similar_prefix_is_not_conflict() {
    let run = TestRunDir::acquire("r2-scene-outputs");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();
    let output = run.file("scene.png");
    let report = run.file("scene.png.report.json");

    let result = run_scene_cli(&path, &[], &output, &report);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(0), "{stderr}");
    assert!(fs::read(&output).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
    let json = fs::read_to_string(&report).unwrap();
    assert!(json.contains("\"logical_assets\":1"), "{json}");
    assert!(dot_entries(run.path()).is_empty(), "不应残留临时文件");

    let missing = run.file("missing.png");
    let failed_output = run.file("compare-failed.png");
    let failed_report = run.file("compare-failed.json");
    let compare_arg = missing.display().to_string();
    let failed = run_scene_cli(
        &path,
        &["--compare", compare_arg.as_str()],
        &failed_output,
        &failed_report,
    );
    let failed_stderr = String::from_utf8_lossy(&failed.stderr);
    assert_eq!(failed.status.code(), Some(1), "{failed_stderr}");
    assert!(
        failed_stderr.contains("读取") || failed_stderr.contains("比较"),
        "{failed_stderr}"
    );
    assert!(!failed_output.exists(), "比较失败时不得留下输出 PNG");
    assert!(!failed_report.exists(), "比较失败时不得留下报告");
    assert!(dot_entries(run.path()).is_empty(), "失败也不应残留临时文件");
}

#[cfg(windows)]
#[test]
fn cli_scene_staging_failure_preserves_existing_output() {
    let run = TestRunDir::acquire("r2-scene-stage-fail");
    let path = run.file("pair.glb");
    write_pair_glb(&path, &png_fixture()).unwrap();
    let output = run.file("existing.png");
    fs::write(&output, b"old-output").unwrap();
    let bad_report = run.file("bad?.json");

    let result = run_scene_cli(&path, &[], &output, &bad_report);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{stderr}");
    assert_eq!(
        fs::read(&output).unwrap(),
        b"old-output",
        "暂存报告失败时旧输出必须保持不变"
    );
    assert!(!bad_report.exists());
    assert!(dot_entries(run.path()).is_empty(), "失败后应清理临时文件");
}
