//! P5.3 / A53：16:9 与 9:16 输出画幅在任意窗口比例下圆形不拉伸；
//! 运行模式观察可调且不覆盖作者机位与默认机位。

#[path = "p5_common/mod.rs"]
mod common;

use std::{path::Path, sync::Arc};

use glam::Vec3;
use stage::{
    asset::{AssetCache, AssetData},
    camera::{Camera, CameraMode, OutputAspect, PixelRect},
    editor::{Command, Mode},
    image_io::unorm8,
    render::{
        self, CLEAR_COLOR, Frame, LETTERBOX_COLOR, RenderOptions, ScenePipeline, SceneResources,
    },
    scene::{AssetId, Scene, Transform, instance},
};

use common::{TestDir, add_box, preset, session_with_box, write_sphere_glb};

struct Rig {
    context: render::GpuContext,
    pipeline: ScenePipeline,
    resources: SceneResources,
    snapshot: stage::scene::SceneSnapshot,
}

fn setup_sphere(dir: &Path) -> Rig {
    let path = dir.join("disc.glb");
    write_sphere_glb(&path, 1.0, 48, 24).expect("写球体夹具");
    let context = render::create_context().expect("本测试需要可用的 wgpu 适配器");
    let pipeline = ScenePipeline::new(&context).expect("场景管线应能在本机建立");
    let mut resources = SceneResources::new();
    let mut scene = Scene::new();
    let mut cache = AssetCache::new();
    let data: Arc<AssetData> = cache.load(&path).expect("加载球体夹具");
    let id = AssetId::new("round").unwrap();
    scene.register_asset(id.clone(), data.bounds).unwrap();
    resources
        .insert(&context, &pipeline, id.clone(), data)
        .unwrap();
    scene
        .add_instance(
            instance("round-0", id.as_str(), Transform::IDENTITY, None).expect("构造实例"),
        )
        .unwrap();
    let snapshot = scene.snapshot().unwrap();
    Rig {
        context,
        pipeline,
        resources,
        snapshot,
    }
}

fn front_camera(aspect: f32) -> Camera {
    Camera {
        position: Vec3::new(0.0, 0.0, 6.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_y_degrees: 45.0,
        aspect,
        near: 0.1,
        far: 100.0,
    }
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

fn is_sphere(pixel: [u8; 4]) -> bool {
    // 球体基础色偏红（r > b），清屏色与黑边都是偏蓝或灰黑，能稳定区分轮廓。
    pixel[0] > pixel[2]
}

struct CircleStats {
    width: u32,
    height: u32,
    center_x: f32,
    center_y: f32,
    pixels: usize,
    outside_rect: usize,
}

fn analyze_circle(frame: &Frame, rect: PixelRect) -> CircleStats {
    let mut min_x = u32::MAX;
    let mut max_x = 0u32;
    let mut min_y = u32::MAX;
    let mut max_y = 0u32;
    let mut pixels = 0usize;
    let mut outside_rect = 0usize;
    for y in 0..frame.height {
        for x in 0..frame.width {
            if !is_sphere(pixel(frame, x, y)) {
                continue;
            }
            pixels += 1;
            if !rect.contains(x, y) {
                outside_rect += 1;
                continue;
            }
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    assert!(pixels > 0, "画面里应有球体像素");
    let width = max_x - min_x + 1;
    let height = max_y - min_y + 1;
    CircleStats {
        width,
        height,
        center_x: (min_x + max_x) as f32 / 2.0,
        center_y: (min_y + max_y) as f32 / 2.0,
        pixels,
        outside_rect,
    }
}

fn assert_letterbox(frame: &Frame, rect: PixelRect, label: &str) {
    let letterbox = LETTERBOX_COLOR;
    let mut wrong = 0usize;
    let mut checked = 0usize;
    for y in 0..frame.height {
        for x in 0..frame.width {
            if rect.contains(x, y) {
                continue;
            }
            checked += 1;
            if pixel(frame, x, y) != letterbox {
                wrong += 1;
            }
        }
    }
    assert!(checked > 0, "{label}：固定画幅在小窗口应有黑边");
    assert_eq!(wrong, 0, "{label}：黑边像素应全部等于 LETTERBOX_COLOR");
}

fn render_case(
    rig: &Rig,
    viewport: (u32, u32),
    output: Option<OutputAspect>,
    label: &str,
) -> (Frame, PixelRect) {
    let (width, height) = viewport;
    let aspect = output.map_or(width as f32 / height as f32, |aspect| aspect.ratio());
    let rect = output.map_or(PixelRect::full(width, height), |aspect| {
        PixelRect::fit_aspect(width, height, aspect)
    });
    let camera = front_camera(aspect);
    let options = RenderOptions::default();
    let (frame, stats) = render::render_scene_in_viewport(
        &rig.context,
        &rig.pipeline,
        &rig.resources,
        &rig.snapshot,
        &camera,
        width,
        height,
        output,
        &options,
    )
    .unwrap_or_else(|error| panic!("{label}：渲染失败 {error:#}"));
    assert_eq!((frame.width, frame.height), (width, height), "{label}");
    assert_eq!(stats.visible_instances, 1, "{label}");
    (frame, rect)
}

fn assert_round_and_centered(frame: &Frame, rect: PixelRect, label: &str) {
    let stats = analyze_circle(frame, rect);
    assert_eq!(stats.outside_rect, 0, "{label}：内框外不应出现物体像素");
    let ratio = stats.width as f32 / stats.height as f32;
    assert!(
        (ratio - 1.0).abs() <= 0.03,
        "{label}：圆形轮廓宽高比 {ratio}（{}x{}）偏离 1 超过 3%",
        stats.width,
        stats.height
    );
    let rect_cx = rect.x as f32 + rect.width as f32 / 2.0;
    let rect_cy = rect.y as f32 + rect.height as f32 / 2.0;
    assert!(
        (stats.center_x - rect_cx).abs() <= 2.0 && (stats.center_y - rect_cy).abs() <= 2.0,
        "{label}：圆心 ({:.1},{:.1}) 应位于内框中心 ({rect_cx:.1},{rect_cy:.1})",
        stats.center_x,
        stats.center_y
    );
    assert!(
        stats.pixels > 4_000,
        "{label}：球体像素过少 {}",
        stats.pixels
    );
    if !rect.is_full(frame.width, frame.height) {
        assert_letterbox(frame, rect, label);
        // 内框内部角落应是场景清屏色，而不是黑边色。
        let clear = unorm8(CLEAR_COLOR);
        let inside_corner = pixel(frame, rect.x + 2, rect.y + 2);
        assert_eq!(inside_corner, clear, "{label}：内框角落应为清屏色");
    }
    let _ = ratio;
}

#[test]
fn circle_is_not_stretched_for_16_9_and_9_16_across_window_ratios() {
    let dir = TestDir::acquire("p5-aspect");
    let rig = setup_sphere(dir.path());
    let cases = [
        (
            (640u32, 640u32),
            Some(OutputAspect::Landscape16x9),
            "正方形窗口 16:9",
        ),
        (
            (640, 640),
            Some(OutputAspect::Portrait9x16),
            "正方形窗口 9:16",
        ),
        (
            (800, 600),
            Some(OutputAspect::Landscape16x9),
            "4:3 窗口 16:9",
        ),
        (
            (800, 600),
            Some(OutputAspect::Portrait9x16),
            "4:3 窗口 9:16",
        ),
        (
            (1280, 720),
            Some(OutputAspect::Portrait9x16),
            "16:9 窗口 9:16",
        ),
        (
            (640, 480),
            Some(OutputAspect::Landscape16x9),
            "缩放窗口 640x480 16:9",
        ),
        (
            (960, 540),
            Some(OutputAspect::Landscape16x9),
            "等比例 960x540 16:9",
        ),
        ((640, 640), None, "窗口比例跟随 1:1"),
    ];
    for (viewport, output, label) in cases {
        let (frame, rect) = render_case(&rig, viewport, output, label);
        if let Some(aspect) = output {
            assert_eq!(rect, PixelRect::fit_aspect(viewport.0, viewport.1, aspect));
            assert_eq!(rect.width % aspect.ratio_parts().0, 0, "{label}");
            assert_eq!(rect.height % aspect.ratio_parts().1, 0, "{label}");
        } else {
            assert_eq!(rect, PixelRect::full(viewport.0, viewport.1));
        }
        assert_round_and_centered(&frame, rect, label);
    }
}

#[test]
fn run_mode_observes_cameras_without_overwriting_author_or_default() {
    let mut session = session_with_box(Mode::Edit);
    add_box(&mut session, "ball", Vec3::ZERO);
    session.set_viewport(1280, 720).unwrap();
    let mut cam = preset("cam-a", [0.0, 1.0, 5.0], [0.0, 0.0, 0.0], 45.0);
    cam.aspect = Some(OutputAspect::Landscape16x9);
    cam.near = Some(0.1);
    cam.far = Some(100.0);
    cam.mode = CameraMode::Free;
    cam.transition_secs = Some(0.5);
    session.apply(Command::AddCamera { preset: cam }).unwrap();
    session
        .apply(Command::SetDefaultCamera {
            id: Some("cam-a".into()),
        })
        .unwrap();
    let author_before = serde_json::to_string(&session.author().cameras).unwrap();
    let default_before = session.author().default_camera.clone();
    session.set_mode(Mode::Run);

    // 运行模式可切机位、改画幅、临时飞行与转向，但作者配置与默认机位不变。
    session
        .apply(Command::ViewSwitchCamera {
            id: "cam-a".into(),
            transition_secs: Some(0.0),
        })
        .unwrap();
    session
        .apply(Command::ViewSetOutputAspect {
            aspect: Some(OutputAspect::Portrait9x16),
        })
        .unwrap();
    session
        .apply(Command::ViewFly {
            forward: 0.5,
            right: 0.25,
            up: 0.0,
        })
        .unwrap();
    session
        .apply(Command::ViewLook {
            yaw_degrees: 12.0,
            pitch_degrees: -3.0,
        })
        .unwrap();
    assert!((session.camera().aspect - 9.0 / 16.0).abs() < 1e-6);
    assert_eq!(
        serde_json::to_string(&session.author().cameras).unwrap(),
        author_before
    );
    assert_eq!(session.author().default_camera, default_before);
    assert!(
        session
            .apply(Command::SaveScene { path: None })
            .unwrap_err()
            .to_string()
            .contains("运行模式")
    );
    // 固定机位即使由作者设过，也仍需按观察模式规则行动；切回默认读取仍是作者原配置。
    assert_eq!(session.default_camera_id().as_deref(), Some("cam-a"));
    let config = session.camera_config().unwrap();
    let stored = config.get("cam-a").unwrap();
    assert_eq!(stored.position, [0.0, 1.0, 5.0]);
    assert_eq!(stored.fov_y, 45.0);
    assert_eq!(stored.aspect, Some(OutputAspect::Landscape16x9));
    assert_eq!(stored.mode, CameraMode::Free);
}
