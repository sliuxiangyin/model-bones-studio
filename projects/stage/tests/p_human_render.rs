//! 数字人舞台渲染：真实 wgpu 设备上建管线、上传蒙皮角色、捕获四种景别与灯光/动作响应。

use glam::Vec3;
use stage::{
    character::{Activity, CharacterAsset, Performance, PerformanceCommand},
    render,
    show::{
        DirectedCamera, Director, LightRig, ShotSize, ShowFrameParams, ShowRenderer, StageLighting,
        TrackingMode,
    },
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const DT: f32 = 1.0 / 60.0;

struct Rig {
    asset: CharacterAsset,
    performance: Performance,
    director: Director,
    lighting: StageLighting,
    renderer: ShowRenderer,
    character: stage::show::GpuCharacter,
}

impl Rig {
    fn new() -> Self {
        let context = render::create_context().expect("本测试需要可用的 wgpu 适配器");
        let renderer = ShowRenderer::new(&context).expect("舞台渲染管线应能在本机建立");
        let asset = CharacterAsset::load(CharacterAsset::default_path()).unwrap();
        let character = renderer.upload_character(&asset).expect("上传角色失败");
        let performance = Performance::new(&asset).unwrap();
        let mut director = Director::new();
        director.set_aspect(WIDTH as f32 / HEIGHT as f32);
        Self {
            asset,
            performance,
            director,
            lighting: StageLighting::default(),
            renderer,
            character,
        }
    }

    fn step(&mut self, dt: f32) -> (DirectedCamera, stage::character::PerformanceFrame) {
        let frame = self.performance.update(&self.asset, dt);
        let camera = self.director.update(dt, &frame.anchors, &frame.state);
        (camera, frame)
    }

    fn run(&mut self, seconds: f32) -> (DirectedCamera, stage::character::PerformanceFrame) {
        let frames = (seconds / DT).round().max(1.0) as usize;
        let mut last = None;
        for _ in 0..frames {
            last = Some(self.step(DT));
        }
        last.unwrap()
    }

    fn capture_full(
        &mut self,
    ) -> (
        render::Frame,
        stage::show::ShowRenderStats,
        DirectedCamera,
        stage::character::PerformanceFrame,
    ) {
        let frame = self.performance.update(&self.asset, 0.0);
        let camera = self.director.update(0.0, &frame.anchors, &frame.state);
        let yaw = frame.anchors.facing.x.atan2(frame.anchors.facing.z);
        let rig: LightRig = self.lighting.solve(frame.anchors.root, yaw);
        let params = ShowFrameParams {
            camera: &camera,
            lighting: &rig,
            character: &self.character,
            palette: &frame.palette,
            anchors: &frame.anchors,
        };
        let (image, stats) = self
            .renderer
            .capture(WIDTH, HEIGHT, &params)
            .expect("舞台捕获失败");
        (image, stats, camera, frame)
    }

    fn capture(&mut self) -> (render::Frame, stage::show::ShowRenderStats) {
        let (image, stats, _, _) = self.capture_full();
        (image, stats)
    }
}

fn luminance(pixel: &[u8]) -> f32 {
    0.2126 * pixel[0] as f32 + 0.7152 * pixel[1] as f32 + 0.0722 * pixel[2] as f32
}

struct Stats {
    mean: f32,
    variance: f32,
    dark: f32,
    bright: f32,
    warm: f32,
}

fn image_stats(frame: &render::Frame) -> Stats {
    let mut sum = 0.0;
    let mut sum2 = 0.0;
    let mut dark = 0usize;
    let mut bright = 0usize;
    let mut warm = 0usize;
    let total = (frame.width * frame.height) as usize;
    for pixel in frame.rgba.chunks_exact(4) {
        let lum = luminance(pixel);
        sum += lum;
        sum2 += lum * lum;
        if lum < 24.0 {
            dark += 1;
        }
        if lum > 140.0 {
            bright += 1;
        }
        if pixel[0] as i32 > pixel[2] as i32 + 24 {
            warm += 1;
        }
    }
    let mean = sum / total as f32;
    let variance = (sum2 / total as f32 - mean * mean).max(0.0);
    Stats {
        mean,
        variance,
        dark: dark as f32 / total as f32,
        bright: bright as f32 / total as f32,
        warm: warm as f32 / total as f32,
    }
}

fn pixel_at(frame: &render::Frame, x: u32, y: u32) -> [u8; 4] {
    let index = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[index],
        frame.rgba[index + 1],
        frame.rgba[index + 2],
        frame.rgba[index + 3],
    ]
}

fn region_brightness(frame: &render::Frame, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for y in y0..y1.min(frame.height) {
        for x in x0..x1.min(frame.width) {
            sum += luminance(&pixel_at(frame, x, y));
            count += 1;
        }
    }
    sum / count.max(1) as f32
}

fn region_diff(a: &render::Frame, b: &render::Frame, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for y in y0..y1.min(a.height) {
        for x in x0..x1.min(a.width) {
            let pa = pixel_at(a, x, y);
            let pb = pixel_at(b, x, y);
            for channel in 0..3 {
                sum += (pa[channel] as f32 - pb[channel] as f32).abs();
            }
            count += 1;
        }
    }
    sum / (count.max(1) * 3) as f32
}

#[test]
fn show_renderer_captures_all_shots() {
    let mut rig = Rig::new();
    println!("backend: {:?}", rig.renderer.backend);
    println!("gpu character: {:?}", rig.character.stats);
    assert_eq!(rig.character.stats.primitives, 2);
    assert!(rig.character.stats.triangles > 10_000);
    rig.run(0.5);

    let mut frames = Vec::new();
    for shot in ShotSize::ALL {
        rig.director.set_shot(shot);
        rig.run(2.8);
        let (frame, stats, camera, perf_frame) = rig.capture_full();
        let image = image_stats(&frame);
        println!(
            "shot={} dist={:.3} stats mean={:.1} var={:.1} dark={:.3} bright={:.3} warm={:.3} draws={} tris={} shadow={} total_ms={:.2}",
            shot.code(),
            camera.distance,
            image.mean,
            image.variance,
            image.dark,
            image.bright,
            image.warm,
            stats.draw_calls,
            stats.triangles,
            stats.shadow_draws,
            stats.total_ms
        );
        assert_eq!(stats.draw_calls, 4, "背景+地面+2 图元");
        assert_eq!(stats.shadow_draws, 2, "阴影通道画两个图元");
        assert!(stats.triangles > 10_000);
        assert!(image.variance > 100.0, "画面不应是纯色：{}", image.variance);
        assert!(
            stats.total_ms < 5_000.0,
            "单帧捕获耗时异常：{}",
            stats.total_ms
        );
        let metrics = camera.framing_metrics(&perf_frame.anchors);
        let face = metrics.face_uv.expect("脸部可投影");
        assert!(
            (0.0..=1.0).contains(&face.x) && (0.0..=1.0).contains(&face.y),
            "{} 景别下脸部应在画面内：{face:?}",
            shot.code()
        );
        frames.push((shot, frame));
    }
    let close = image_stats(&frames[0].1);
    let wide = image_stats(&frames[3].1);
    println!(
        "close bright={:.3} wide bright={:.3}",
        close.bright, wide.bright
    );
    assert!(close.bright > wide.bright, "特写应有更大比例的角色亮部");
}

#[test]
fn show_renderer_responds_to_lighting_and_actions() {
    let mut rig = Rig::new();
    rig.run(0.5);
    let (base, _) = rig.capture();
    let base_stats = image_stats(&base);

    // 关闭主光：整体变暗，阴影消失。
    let saved = rig.lighting.clone();
    rig.lighting.key_enabled = false;
    let (no_key, _) = rig.capture();
    let no_key_stats = image_stats(&no_key);
    println!(
        "key on mean={:.1} off mean={:.1}",
        base_stats.mean, no_key_stats.mean
    );
    assert!(
        no_key_stats.mean < base_stats.mean - 5.0,
        "关闭聚光灯应明显变暗"
    );
    rig.lighting = saved.clone();

    // 补光改为纯红：画面暖色比例上升。
    rig.lighting.fill_color = [1.0, 0.05, 0.05];
    rig.lighting.fill_intensity = 2.2;
    let (red_fill, _) = rig.capture();
    let red_stats = image_stats(&red_fill);
    println!(
        "fill warm base={:.3} red={:.3}",
        base_stats.warm, red_stats.warm
    );
    assert!(
        red_stats.warm > base_stats.warm + 0.02,
        "红色补光应改变画面色调"
    );
    rig.lighting = saved.clone();

    // 背景调暗：画面上部区域亮度下降。
    rig.lighting.background_intensity = 0.2;
    let (dim_bg, _) = rig.capture();
    let top_base = region_brightness(&base, 0, 0, WIDTH, 40);
    let top_dim = region_brightness(&dim_bg, 0, 0, WIDTH, 40);
    println!("background top base={top_base:.1} dim={top_dim:.1}");
    assert!(top_dim < top_base - 1.0, "调暗背景应让顶部变暗");
    rig.lighting = saved;

    // 动作：待机与挥手峰值的上半身画面应明显不同。
    rig.director.set_shot(ShotSize::Medium);
    rig.run(2.4);
    let (idle, _) = rig.capture();
    rig.performance.command(PerformanceCommand::Wave);
    rig.run(0.9);
    let frame = rig.performance.update(&rig.asset, 0.0);
    assert_eq!(frame.state.activity, Activity::Waving);
    let (waving, _) = rig.capture();
    let diff = region_diff(&idle, &waving, 0, 0, WIDTH, HEIGHT / 2);
    println!("idle vs wave upper-half diff={diff:.2}");
    assert!(diff > 1.5, "挥手应改变上半身画面：{diff}");

    // 行走在世界空间产生位移后，环绕相机仍把角色放在画面中部附近。
    rig.performance.place(Vec3::ZERO, 0.0);
    rig.performance.command(PerformanceCommand::Walk);
    rig.director.set_shot(ShotSize::Full);
    rig.director.set_tracking(TrackingMode::Orbit);
    rig.run(3.0);
    let frame = rig.performance.update(&rig.asset, 0.0);
    assert_eq!(frame.state.activity, Activity::Walking);
    let (walking, _) = rig.capture();
    let walk_stats = image_stats(&walking);
    println!(
        "walk mean={:.1} var={:.1}",
        walk_stats.mean, walk_stats.variance
    );
    assert!(walk_stats.variance > 100.0);
    let camera = rig.director.update(0.0, &frame.anchors, &frame.state);
    let metrics = camera.framing_metrics(&frame.anchors);
    let root = metrics.root_uv.expect("脚底可投影");
    assert!(
        (0.15..=0.85).contains(&root.x),
        "环绕跟随时角色应保持在画面中部：{root:?}"
    );
}
