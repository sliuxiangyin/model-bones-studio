//! P4 光照路径冒烟：着色器与管线能在本机 GPU 上建立，三种灯型、阴影槽位、
//! 混合与镂空材质、多重采样与环境照明都能出图；没有灯光配置时仍走 P1 路径。
//!
//! 夹具来自 workspace/tests/stage/P4/assets（由 projects/stage/tools/make_p4_fixtures.py
//! 生成，来源与许可见该目录 SOURCES.md）。本文件只读夹具，不写盘。

use std::{path::PathBuf, sync::Arc};

use glam::{Quat, Vec3};
use serde_json::json;
use stage::{
    asset::{AssetCache, AssetData},
    camera::{Camera, default_view_direction, frame_bounds},
    environment::{FrameLighting, HdrImage, load_hdr, resolve_lighting},
    image_io::unorm8,
    render::{self, CLEAR_COLOR, Frame, RenderOptions, RenderStats, ScenePipeline, SceneResources},
    scene::{AssetId, Scene, SceneSnapshot, Transform, instance, interpret},
};

fn fixture(name: &str) -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root.join("workspace/tests/stage/P4/assets").join(name)
}

/// 一次测试用到的设备、管线、已上传资产与场景。
struct Rig {
    context: render::GpuContext,
    pipeline: ScenePipeline,
    resources: SceneResources,
    scene: Scene,
}

/// 按夹具名登记资产并按给定位置放实例；placements 的下标对应 names 的下标。
fn setup(names: &[&str], placements: &[(usize, Vec3)]) -> Rig {
    let transforms: Vec<(usize, Transform)> = placements
        .iter()
        .map(|(index, offset)| (*index, Transform::from_translation(*offset)))
        .collect();
    setup_at(names, &transforms)
}

/// 同 `setup`，但每个实例可以带旋转与缩放。
fn setup_at(names: &[&str], placements: &[(usize, Transform)]) -> Rig {
    let context = render::create_context().expect("本测试需要可用的 wgpu 适配器");
    let pipeline = ScenePipeline::new(&context).expect("光照管线应能在本机建立");
    let mut resources = SceneResources::new();
    let mut scene = Scene::new();
    let mut cache = AssetCache::new();
    let mut ids: Vec<AssetId> = Vec::new();
    for name in names {
        let path = fixture(name);
        let data: Arc<AssetData> = cache
            .load(&path)
            .unwrap_or_else(|error| panic!("加载夹具 {} 失败：{error:#}", path.display()));
        let id = AssetId::new(name.trim_end_matches(".glb")).expect("夹具名可作资产 ID");
        scene
            .register_asset(id.clone(), data.bounds)
            .expect("登记资产失败");
        resources
            .insert(&context, &pipeline, id.clone(), Arc::clone(&data))
            .expect("上传资产失败");
        ids.push(id);
    }
    for (index, transform) in placements {
        scene
            .add_instance(
                instance(
                    &format!("obj{index}"),
                    ids[*index].as_str(),
                    *transform,
                    None,
                )
                .expect("构造实例失败"),
            )
            .expect("加入实例失败");
    }
    Rig {
        context,
        pipeline,
        resources,
        scene,
    }
}

fn camera_for(snapshot: &SceneSnapshot, width: u32, height: u32) -> Camera {
    frame_bounds(
        &snapshot.bounds,
        width as f32 / height as f32,
        45.0,
        default_view_direction(),
    )
}

fn lighting(
    lights: serde_json::Value,
    environment: serde_json::Value,
    image: Option<Arc<HdrImage>>,
) -> FrameLighting {
    resolve_lighting(&interpret(&lights, &environment), image)
}

fn draw(
    rig: &Rig,
    snapshot: &SceneSnapshot,
    camera: &Camera,
    width: u32,
    height: u32,
    options: &RenderOptions,
) -> (Frame, RenderStats) {
    render::render_scene(
        &rig.context,
        &rig.pipeline,
        &rig.resources,
        snapshot,
        camera,
        width,
        height,
        options,
    )
    .expect("渲染失败")
}

fn background() -> [u8; 4] {
    unorm8(CLEAR_COLOR)
}

fn non_background_pixels(frame: &Frame) -> usize {
    let background = background();
    frame
        .rgba
        .chunks_exact(4)
        .filter(|pixel| *pixel != background.as_slice())
        .count()
}

/// 两帧之间取值不同的像素数。
fn differing_pixels(left: &Frame, right: &Frame) -> usize {
    left.rgba
        .chunks_exact(4)
        .zip(right.rgba.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count()
}

fn rgb_sum(pixel: &[u8]) -> u32 {
    u32::from(pixel[0]) + u32::from(pixel[1]) + u32::from(pixel[2])
}

/// `right` 比 `left` 更暗的像素数（按 RGB 之和比较）。
fn darker_pixels(left: &Frame, right: &Frame) -> usize {
    left.rgba
        .chunks_exact(4)
        .zip(right.rgba.chunks_exact(4))
        .filter(|(a, b)| rgb_sum(b) < rgb_sum(a))
        .count()
}

/// `right` 比 `left` 更亮的像素数（按 RGB 之和比较）。
fn brighter_pixels(left: &Frame, right: &Frame) -> usize {
    left.rgba
        .chunks_exact(4)
        .zip(right.rgba.chunks_exact(4))
        .filter(|(a, b)| rgb_sum(b) > rgb_sum(a))
        .count()
}

fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
    let index = (y as usize * frame.width as usize + x as usize) * 4;
    [
        frame.rgba[index],
        frame.rgba[index + 1],
        frame.rgba[index + 2],
        frame.rgba[index + 3],
    ]
}

#[test]
fn directional_light_renders_and_differs_from_the_unlit_path() {
    let rig = setup(
        &["sphere_dielectric.glb", "sphere_metal.glb"],
        &[
            (0, Vec3::new(-0.8, 0.0, 0.0)),
            (1, Vec3::new(0.8, 0.0, 0.0)),
        ],
    );
    let snapshot = rig.scene.snapshot().unwrap();
    let camera = camera_for(&snapshot, 96, 64);

    let (unlit, unlit_stats) = draw(&rig, &snapshot, &camera, 96, 64, &RenderOptions::default());
    assert!(
        unlit_stats.lit.is_none(),
        "没有灯光配置时仍走 P1 无光照路径"
    );
    assert!(non_background_pixels(&unlit) > 0);

    let frame_lighting = lighting(
        json!([{
            "id": "sun",
            "kind": "directional",
            "intensity": 3.0,
            "direction": [0.4, -1.0, 0.3]
        }]),
        json!({}),
        None,
    );
    let options = RenderOptions {
        lighting: Some(frame_lighting),
        ..RenderOptions::default()
    };
    let (lit, lit_stats) = draw(&rig, &snapshot, &camera, 96, 64, &options);
    let stats = lit_stats.lit.expect("带灯光配置时应走光照路径");
    assert_eq!(stats.lights, 1);
    assert_eq!(stats.lights_dropped, 0);
    assert_eq!(stats.shadow_lights, 1);
    assert_eq!(stats.shadow_passes, 1);
    assert_eq!(stats.shadow_dropped, 0);
    assert!(!stats.environment);
    assert_eq!(stats.samples, 1);
    assert!(non_background_pixels(&lit) > 0);
    assert!(
        differing_pixels(&lit, &unlit) > 0,
        "加灯后画面应与无光照画面不同"
    );
}

#[test]
fn point_and_spot_lights_use_their_own_shadow_slots() {
    let rig = setup(&["marker_box.glb"], &[(0, Vec3::ZERO)]);
    let snapshot = rig.scene.snapshot().unwrap();
    let camera = camera_for(&snapshot, 96, 64);

    let frame_lighting = lighting(
        json!([
            { "id": "sun", "kind": "directional", "intensity": 2.0, "direction": [0.3, -1.0, 0.2] },
            { "id": "bulb", "kind": "point", "intensity": 20.0, "position": [1.5, 2.0, 1.0], "range": 8.0 },
            {
                "id": "lamp",
                "kind": "spot",
                "intensity": 30.0,
                "position": [-1.5, 2.5, 1.0],
                "direction": [0.3, -1.0, -0.2],
                "inner_angle_deg": 20.0,
                "outer_angle_deg": 35.0
            }
        ]),
        json!({}),
        None,
    );
    let options = RenderOptions {
        lighting: Some(frame_lighting),
        ..RenderOptions::default()
    };
    let (lit, lit_stats) = draw(&rig, &snapshot, &camera, 96, 64, &options);
    let stats = lit_stats.lit.expect("带灯光配置时应走光照路径");
    assert_eq!(stats.lights, 3);
    assert_eq!(stats.shadow_lights, 3);
    assert_eq!(
        stats.shadow_passes, 8,
        "方向光 1 个、聚光 1 个、点光 6 个面"
    );
    assert!(non_background_pixels(&lit) > 0);
}

#[test]
fn shadows_can_be_switched_off_per_light() {
    // 悬空的盒子加一块朝上的地面：阴影只有落在接收面上才看得见。
    let rig = setup_at(
        &["marker_box.glb", "sheet_double.glb"],
        &[
            (0, Transform::from_translation(Vec3::new(0.0, 0.2, 0.0))),
            (
                1,
                Transform::from_translation(Vec3::new(0.0, -0.5, 0.0))
                    .with_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2))
                    .with_scale(Vec3::splat(2.0)),
            ),
        ],
    );
    let snapshot = rig.scene.snapshot().unwrap();
    let camera = camera_for(&snapshot, 96, 64);

    let none = lighting(
        json!([
            { "id": "sun", "kind": "directional", "intensity": 2.0, "direction": [0.3, -1.0, 0.2], "cast_shadow": false },
            { "id": "fill", "kind": "directional", "intensity": 1.0, "direction": [-0.4, -1.0, -0.3], "cast_shadow": false }
        ]),
        json!({}),
        None,
    );
    let options = RenderOptions {
        lighting: Some(none),
        ..RenderOptions::default()
    };
    let (unshadowed, unshadowed_stats) = draw(&rig, &snapshot, &camera, 96, 64, &options);
    let unshadowed_lit = unshadowed_stats.lit.unwrap();
    assert_eq!(unshadowed_lit.lights, 2);
    assert_eq!(unshadowed_lit.shadow_lights, 0);
    assert_eq!(unshadowed_lit.shadow_passes, 0);

    let one = lighting(
        json!([
            { "id": "sun", "kind": "directional", "intensity": 2.0, "direction": [0.3, -1.0, 0.2], "cast_shadow": true },
            { "id": "fill", "kind": "directional", "intensity": 1.0, "direction": [-0.4, -1.0, -0.3], "cast_shadow": false }
        ]),
        json!({}),
        None,
    );
    let options = RenderOptions {
        lighting: Some(one),
        ..RenderOptions::default()
    };
    let (shadowed, shadowed_stats) = draw(&rig, &snapshot, &camera, 96, 64, &options);
    let shadowed_lit = shadowed_stats.lit.unwrap();
    assert_eq!(shadowed_lit.shadow_lights, 1);
    assert_eq!(shadowed_lit.shadow_passes, 1);
    assert!(
        darker_pixels(&unshadowed, &shadowed) > 0,
        "启用阴影后应有像素变暗"
    );
    assert_eq!(
        brighter_pixels(&unshadowed, &shadowed),
        0,
        "阴影只挡光，不应让任何像素变亮"
    );
}

#[test]
fn lights_beyond_the_limits_are_counted() {
    let rig = setup(&["marker_box.glb"], &[(0, Vec3::ZERO)]);
    let snapshot = rig.scene.snapshot().unwrap();
    let camera = camera_for(&snapshot, 96, 64);

    let lights: Vec<serde_json::Value> = (0..10)
        .map(|index| {
            json!({
                "id": format!("sun{index}"),
                "kind": "directional",
                "intensity": 0.5,
                "direction": [0.2 * index as f32, -1.0, 0.3]
            })
        })
        .collect();
    let frame_lighting = lighting(serde_json::Value::Array(lights), json!({}), None);
    let options = RenderOptions {
        lighting: Some(frame_lighting),
        ..RenderOptions::default()
    };
    let (_frame, lit_stats) = draw(&rig, &snapshot, &camera, 96, 64, &options);
    let stats = lit_stats.lit.unwrap();
    assert_eq!(stats.lights, 8, "着色器一次最多 8 盏灯");
    assert_eq!(stats.lights_dropped, 2);
    assert_eq!(stats.shadow_lights, 4, "方向光与聚光共用 4 张阴影贴图");
    assert_eq!(stats.shadow_dropped, 4);
}

#[test]
fn msaa_four_samples_resolves_to_a_frame() {
    let rig = setup(&["slanted_edge.glb"], &[(0, Vec3::ZERO)]);
    let snapshot = rig.scene.snapshot().unwrap();
    let camera = camera_for(&snapshot, 128, 96);

    let frame_lighting = lighting(
        json!([{ "id": "sun", "kind": "directional", "intensity": 3.0, "direction": [0.3, -1.0, 0.4] }]),
        json!({}),
        None,
    );
    let single = RenderOptions {
        lighting: Some(frame_lighting.clone()),
        sample_count: 1,
        ..RenderOptions::default()
    };
    let multi = RenderOptions {
        lighting: Some(frame_lighting),
        sample_count: 4,
        ..RenderOptions::default()
    };
    let (one, one_stats) = draw(&rig, &snapshot, &camera, 128, 96, &single);
    let (four, four_stats) = draw(&rig, &snapshot, &camera, 128, 96, &multi);
    assert_eq!(one_stats.lit.unwrap().samples, 1);
    assert_eq!(four_stats.lit.unwrap().samples, 4);
    assert!(non_background_pixels(&one) > 0);
    assert!(non_background_pixels(&four) > 0);
    let single_edges = non_background_pixels(&one) as i64;
    let multi_edges = non_background_pixels(&four) as i64;
    assert!(
        (single_edges - multi_edges).abs() < single_edges / 4,
        "多重采样只改边缘像素，覆盖面积不应大幅变化：{single_edges} 与 {multi_edges}"
    );
}

#[test]
fn blend_and_mask_materials_are_drawn() {
    let rig = setup(
        &["glass_pane.glb", "leaf_cutout.glb", "marker_box.glb"],
        &[
            (0, Vec3::new(0.0, 0.0, 0.6)),
            (1, Vec3::new(0.0, 0.0, 0.0)),
            (2, Vec3::new(0.0, 0.0, -0.6)),
        ],
    );
    let snapshot = rig.scene.snapshot().unwrap();
    let camera = camera_for(&snapshot, 96, 64);

    let frame_lighting = lighting(
        json!([{ "id": "sun", "kind": "directional", "intensity": 3.0, "direction": [0.3, -1.0, 0.4] }]),
        json!({}),
        None,
    );
    let options = RenderOptions {
        lighting: Some(frame_lighting),
        ..RenderOptions::default()
    };
    let (frame, lit_stats) = draw(&rig, &snapshot, &camera, 96, 64, &options);
    let stats = lit_stats.lit.unwrap();
    assert!(stats.blend_draws >= 1, "玻璃应走混合透明");
    assert!(stats.mask_draws >= 1, "镂空叶片应走 alpha 测试");
    assert!(stats.opaque_draws >= 1, "标记盒应走不透明");
    assert_eq!(
        stats.blend_draws + stats.mask_draws + stats.opaque_draws,
        lit_stats.draw_calls
    );
    assert!(non_background_pixels(&frame) > 0);
}

#[test]
fn environment_background_and_lighting_are_independent() {
    let rig = setup(&["sphere_dielectric.glb"], &[(0, Vec3::ZERO)]);
    let snapshot = rig.scene.snapshot().unwrap();
    let width = 96;
    let height = 64;
    let camera = camera_for(&snapshot, width, height);
    let image = Arc::new(load_hdr(&fixture("env_studio.hdr")).expect("解码环境图失败"));
    let clear = background();

    let background_only = lighting(
        json!([]),
        json!({
            "hdri": "env_studio.hdr",
            "background": { "enabled": true },
            "lighting": { "enabled": false }
        }),
        Some(Arc::clone(&image)),
    );
    let options = RenderOptions {
        lighting: Some(background_only),
        ..RenderOptions::default()
    };
    let (frame, stats) = draw(&rig, &snapshot, &camera, width, height, &options);
    assert!(stats.lit.unwrap().environment);
    assert_ne!(pixel(&frame, 1, 1), clear, "背景启用时角落应画出环境图");
    assert_ne!(pixel(&frame, width - 2, height - 2), clear);

    let lighting_only = lighting(
        json!([]),
        json!({
            "hdri": "env_studio.hdr",
            "background": { "enabled": false },
            "lighting": { "enabled": true }
        }),
        Some(Arc::clone(&image)),
    );
    let options = RenderOptions {
        lighting: Some(lighting_only),
        ..RenderOptions::default()
    };
    let (lit_frame, lit_stats) = draw(&rig, &snapshot, &camera, width, height, &options);
    assert!(lit_stats.lit.unwrap().environment);
    assert_eq!(pixel(&lit_frame, 1, 1), clear, "背景关闭时角落仍是清屏色");
    assert!(
        non_background_pixels(&lit_frame) > 0,
        "照明启用时物体应被环境光照亮"
    );
    assert_ne!(frame.rgba, lit_frame.rgba, "背景与照明两层互不影响");

    let both_off = lighting(
        json!([]),
        json!({
            "hdri": "env_studio.hdr",
            "background": { "enabled": false },
            "lighting": { "enabled": false }
        }),
        Some(image),
    );
    let options = RenderOptions {
        lighting: Some(both_off),
        ..RenderOptions::default()
    };
    let (dark_frame, dark_stats) = draw(&rig, &snapshot, &camera, width, height, &options);
    assert!(
        !dark_stats.lit.unwrap().environment,
        "两层都关时不需要环境图"
    );
    assert_eq!(pixel(&dark_frame, 1, 1), clear);
}
