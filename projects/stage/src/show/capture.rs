//! 数字人舞台取证捕获：在真实 GPU 上按固定步长跑脚本化场景，
//! 输出 PNG 帧、联系表与 report.json（静态构图、步态位移、挥手、环绕、过渡改选、灯光对比）。

use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow};
use glam::Vec3;
use serde_json::{Value, json};

use crate::{
    character::{
        Activity, CharacterAsset, LoadOptions, Performance, PerformanceCommand, PerformanceFrame,
    },
    image_io::{encode_png, write_atomic},
    render::{self, Frame},
    show::{
        DirectedCamera, Director, FramingMetrics, GpuCharacter, SHADOW_MAP_SIZE, SHOW_MSAA_SAMPLES,
        ShotSize, ShowFrameParams, ShowRenderer, StageLighting, TrackingMode,
    },
};

/// 取证捕获的固定模拟步长（秒）。
pub const CAPTURE_DT: f32 = 1.0 / 60.0;
/// 默认捕获画面宽。
pub const DEFAULT_CAPTURE_WIDTH: u32 = 800;
/// 默认捕获画面高。
pub const DEFAULT_CAPTURE_HEIGHT: u32 = 450;

/// 一次捕获运行的选项。
#[derive(Debug, Clone)]
pub struct CaptureOptions {
    pub output_dir: PathBuf,
    pub width: u32,
    pub height: u32,
    pub character_path: Option<PathBuf>,
    pub idle_clip: Option<String>,
    pub walk_clip: Option<String>,
    pub walk_speed_override_mps: Option<f32>,
    pub target_height_m: Option<f32>,
}

impl CaptureOptions {
    pub fn new(output_dir: impl Into<PathBuf>) -> Self {
        Self {
            output_dir: output_dir.into(),
            width: DEFAULT_CAPTURE_WIDTH,
            height: DEFAULT_CAPTURE_HEIGHT,
            character_path: None,
            idle_clip: None,
            walk_clip: None,
            walk_speed_override_mps: None,
            target_height_m: None,
        }
    }
}

fn round(value: f32, digits: i32) -> f64 {
    let factor = 10f64.powi(digits);
    (f64::from(value) * factor).round() / factor
}

fn vec3_json(v: Vec3) -> Value {
    json!([round(v.x, 4), round(v.y, 4), round(v.z, 4)])
}

fn opt_f32(value: Option<f32>, digits: i32) -> Value {
    match value {
        Some(value) => json!(round(value, digits)),
        None => Value::Null,
    }
}

fn metrics_json(metrics: &FramingMetrics) -> Value {
    let uv = |value: Option<glam::Vec2>| match value {
        Some(value) => json!([round(value.x, 4), round(value.y, 4)]),
        None => Value::Null,
    };
    json!({
        "shot": metrics.shot.code(),
        "face_uv": uv(metrics.face_uv),
        "head_top_uv": uv(metrics.head_top_uv),
        "head_center_uv": uv(metrics.head_center_uv),
        "hips_uv": uv(metrics.hips_uv),
        "root_uv": uv(metrics.root_uv),
        "feet_uv": uv(metrics.feet_uv),
        "head_fill": opt_f32(metrics.head_fill, 4),
        "body_fill": opt_f32(metrics.body_fill, 4),
        "torso_fill": opt_f32(metrics.torso_fill, 4),
        "all_in_frame": metrics.all_in_frame,
    })
}

fn camera_json(camera: &DirectedCamera) -> Value {
    json!({
        "shot": camera.shot.code(),
        "tracking": camera.tracking.code(),
        "distance_m": round(camera.distance, 4),
        "azimuth_deg": round(camera.azimuth_deg, 2),
        "relative_azimuth_deg": round(camera.relative_azimuth_deg, 2),
        "pitch_deg": round(camera.pitch_deg, 2),
        "fov_y_deg": round(camera.fov_y_degrees, 2),
        "position": vec3_json(camera.position),
        "target": vec3_json(camera.target),
    })
}

struct ImageStats {
    mean: f32,
    variance: f32,
    dark: f32,
    bright: f32,
    warm: f32,
    top_mean: f32,
}

fn luminance(pixel: &[u8]) -> f32 {
    0.2126 * f32::from(pixel[0]) + 0.7152 * f32::from(pixel[1]) + 0.0722 * f32::from(pixel[2])
}

fn image_stats(frame: &Frame) -> ImageStats {
    let total = (frame.width * frame.height) as usize;
    let mut sum = 0.0f32;
    let mut sum2 = 0.0f32;
    let mut dark = 0usize;
    let mut bright = 0usize;
    let mut warm = 0usize;
    let top_rows = (frame.height / 8).max(1);
    let mut top_sum = 0.0f32;
    let mut top_count = 0usize;
    for (index, pixel) in frame.rgba.chunks_exact(4).enumerate() {
        let lum = luminance(pixel);
        sum += lum;
        sum2 += lum * lum;
        if lum < 24.0 {
            dark += 1;
        }
        if lum > 140.0 {
            bright += 1;
        }
        if i32::from(pixel[0]) > i32::from(pixel[2]) + 24 {
            warm += 1;
        }
        let y = index / frame.width as usize;
        if (y as u32) < top_rows {
            top_sum += lum;
            top_count += 1;
        }
    }
    let mean = sum / total as f32;
    ImageStats {
        mean,
        variance: (sum2 / total as f32 - mean * mean).max(0.0),
        dark: dark as f32 / total as f32,
        bright: bright as f32 / total as f32,
        warm: warm as f32 / total as f32,
        top_mean: top_sum / top_count.max(1) as f32,
    }
}

struct Session {
    asset: CharacterAsset,
    renderer: ShowRenderer,
    character: GpuCharacter,
    performance: Performance,
    director: Director,
    lighting: StageLighting,
    width: u32,
    height: u32,
    dir: PathBuf,
    scenario: String,
    time_s: f32,
    records: Vec<Value>,
    files: Vec<String>,
    timings: Vec<(f64, f64, f64)>,
}

impl Session {
    fn new(options: &CaptureOptions) -> Result<Self> {
        let path = options
            .character_path
            .clone()
            .unwrap_or_else(CharacterAsset::default_path);
        let load_options = LoadOptions {
            target_height_m: options.target_height_m,
            idle_clip: options.idle_clip.clone(),
            walk_clip: options.walk_clip.clone(),
            walk_speed_override_mps: options.walk_speed_override_mps,
            ..Default::default()
        };
        let asset = CharacterAsset::load_with_options(&path, &load_options)
            .with_context(|| format!("加载角色失败：{}", path.display()))?;
        let context = render::create_context().context("创建舞台 GPU 设备失败")?;
        let renderer = ShowRenderer::new(&context).context("创建舞台渲染器失败")?;
        let character = renderer.upload_character(&asset).context("上传角色失败")?;
        let performance = Performance::new(&asset).context("初始化角色动作状态机失败")?;
        let mut director = Director::new();
        director.set_aspect(options.width as f32 / options.height as f32);
        fs::create_dir_all(&options.output_dir)
            .with_context(|| format!("无法创建捕获输出目录 {}", options.output_dir.display()))?;
        Ok(Self {
            asset,
            renderer,
            character,
            performance,
            director,
            lighting: StageLighting::default(),
            width: options.width,
            height: options.height,
            dir: options.output_dir.clone(),
            scenario: String::new(),
            time_s: 0.0,
            records: Vec::new(),
            files: Vec::new(),
            timings: Vec::new(),
        })
    }

    fn reset_show(&mut self) {
        self.performance.reset(&self.asset);
        self.performance.place(Vec3::ZERO, 0.0);
        self.director = Director::new();
        self.director
            .set_aspect(self.width as f32 / self.height as f32);
        self.lighting = StageLighting::default();
        self.time_s = 0.0;
    }

    fn step(&mut self, dt: f32) -> (DirectedCamera, PerformanceFrame) {
        let frame = self.performance.update(&self.asset, dt);
        let camera = self.director.update(dt, &frame.anchors, &frame.state);
        self.time_s += dt;
        (camera, frame)
    }

    fn advance(&mut self, seconds: f32) -> (DirectedCamera, PerformanceFrame) {
        let steps = (seconds / CAPTURE_DT).round().max(1.0) as usize;
        let mut last = None;
        for _ in 0..steps {
            last = Some(self.step(CAPTURE_DT));
        }
        last.expect("advance 至少推进一步")
    }

    fn capture(&mut self, name: &str) -> Result<Value> {
        let frame = self.performance.update(&self.asset, 0.0);
        let camera = self.director.update(0.0, &frame.anchors, &frame.state);
        let rig = self
            .lighting
            .solve(frame.anchors.root, frame.state.heading_yaw);
        let params = ShowFrameParams {
            camera: &camera,
            lighting: &rig,
            character: &self.character,
            palette: &frame.palette,
            anchors: &frame.anchors,
        };
        let (image, stats) = self
            .renderer
            .capture(self.width, self.height, &params)
            .with_context(|| format!("捕获 {name} 失败"))?;
        let png = encode_png(image.width, image.height, &image.rgba)?;
        let file = format!("{name}.png");
        write_atomic(&self.dir.join(&file), &png)?;
        let pixels = image_stats(&image);
        self.timings
            .push((stats.encode_submit_ms, stats.gpu_wait_ms, stats.total_ms));
        self.files.push(file.clone());
        let metrics = camera.framing_metrics(&frame.anchors);
        let record = json!({
            "index": self.records.len(),
            "scenario": self.scenario,
            "name": name,
            "file": file,
            "time_s": round(self.time_s, 3),
            "activity": frame.state.activity.code(),
            "activity_label_zh": frame.state.activity.label_zh(),
            "root": vec3_json(frame.state.position),
            "heading_yaw_deg": round(frame.state.heading_yaw.to_degrees(), 2),
            "speed_mps": round(frame.state.speed_mps, 3),
            "walk_weight": round(frame.state.walk_weight, 3),
            "turn_progress": round(frame.state.turn_progress, 3),
            "wave_amount": round(frame.state.wave_amount, 3),
            "camera": camera_json(&camera),
            "metrics": metrics_json(&metrics),
            "anchors": {
                "hips": vec3_json(frame.anchors.hips),
                "head_center": vec3_json(frame.anchors.head_center),
                "head_top": vec3_json(frame.anchors.head_top),
                "left_foot": vec3_json(frame.anchors.left_foot),
                "right_foot": vec3_json(frame.anchors.right_foot),
                "right_hand": vec3_json(frame.anchors.right_hand),
                "height_m": round(frame.anchors.height, 4),
            },
            "render": stats.to_json(),
            "image": {
                "mean_luma": round(pixels.mean, 2),
                "variance": round(pixels.variance, 2),
                "dark_fraction": round(pixels.dark, 4),
                "bright_fraction": round(pixels.bright, 4),
                "warm_fraction": round(pixels.warm, 4),
                "top_mean_luma": round(pixels.top_mean, 2),
            },
        });
        self.records.push(record.clone());
        Ok(record)
    }
}

fn contact_sheet(
    session: &Session,
    name: &str,
    files: &[String],
    cols: usize,
    cell_w: u32,
) -> Result<String> {
    if files.is_empty() {
        return Err(anyhow!("联系表 {name} 没有输入帧"));
    }
    let cols = cols.max(1);
    let cell_h = ((cell_w as f32) * (session.height as f32 / session.width as f32))
        .round()
        .max(1.0) as u32;
    let gap = 8u32;
    let rows = files.len().div_ceil(cols) as u32;
    let sheet_w = cols as u32 * cell_w + (cols as u32 + 1) * gap;
    let sheet_h = rows * cell_h + (rows + 1) * gap;
    let mut canvas = image::RgbaImage::from_pixel(sheet_w, sheet_h, image::Rgba([12, 14, 20, 255]));
    for (index, file) in files.iter().enumerate() {
        let path = session.dir.join(file);
        let image = image::open(&path)
            .with_context(|| format!("无法读取联系表帧 {}", path.display()))?
            .to_rgba8();
        let thumb = image::imageops::resize(
            &image,
            cell_w,
            cell_h,
            image::imageops::FilterType::Triangle,
        );
        let col = index as u32 % cols as u32;
        let row = index as u32 / cols as u32;
        let x = gap + col * (cell_w + gap);
        let y = gap + row * (cell_h + gap);
        image::imageops::overlay(&mut canvas, &thumb, i64::from(x), i64::from(y));
    }
    let png = encode_png(sheet_w, sheet_h, canvas.as_raw())?;
    let out = format!("{name}.png");
    write_atomic(&session.dir.join(&out), &png)?;
    Ok(out)
}

fn scenario_shots(session: &mut Session) -> Result<Value> {
    session.scenario = "shots".into();
    session.reset_show();
    let mut rows = Vec::new();
    let mut files = Vec::new();
    for shot in ShotSize::ALL {
        session.director.set_shot(shot);
        session.advance(2.8);
        let record = session.capture(&format!("shot-{}", shot.code()))?;
        files.push(record["file"].as_str().unwrap_or_default().to_string());
        rows.push(json!({
            "shot": shot.code(),
            "label_zh": shot.label_zh(),
            "distance_m": record["camera"]["distance_m"],
            "face_uv": record["metrics"]["face_uv"],
            "head_top_uv": record["metrics"]["head_top_uv"],
            "root_uv": record["metrics"]["root_uv"],
            "head_fill": record["metrics"]["head_fill"],
            "body_fill": record["metrics"]["body_fill"],
            "torso_fill": record["metrics"]["torso_fill"],
            "all_in_frame": record["metrics"]["all_in_frame"],
            "file": record["file"],
            "mean_luma": record["image"]["mean_luma"],
        }));
    }
    let sheet = contact_sheet(session, "sheet-shots", &files, 2, 380)?;
    Ok(json!({ "shots": rows, "sheet": sheet }))
}

fn scenario_gait(session: &mut Session) -> Result<Value> {
    session.scenario = "gait".into();
    session.reset_show();
    session.director.set_tracking(TrackingMode::Follow);
    session.director.set_shot(ShotSize::Full);
    session.advance(1.0);
    let mut files = Vec::new();
    let total_steps = 480usize; // 8.0 s
    let walk_cmd = 60usize; // t = 1.0 s
    let stop_cmd = 300usize; // t = 5.0 s
    let turn_cmd = 360usize; // t = 6.0 s
    let capture_every = 10usize; // 6 fps
    let mut walk_start: Option<(f32, Vec3)> = None;
    let mut walk_end: Option<(f32, Vec3)> = None;
    let mut turn_start: Option<(f32, f32)> = None;
    let mut turn_end: Option<f32> = None;
    let mut max_speed = 0.0f32;
    let mut z_monotonic = true;
    let mut last_walk_z = f32::NEG_INFINITY;
    let mut activities: Vec<String> = Vec::new();
    let mut walk_raw_y: Vec<f32> = Vec::new();
    let mut walk_smooth_y: Vec<f32> = Vec::new();
    let mut max_track_error = 0.0f32;
    for step in 0..total_steps {
        if step == walk_cmd {
            session.performance.command(PerformanceCommand::Walk);
        }
        if step == stop_cmd {
            session.performance.command(PerformanceCommand::Stop);
        }
        if step == turn_cmd {
            session.performance.command(PerformanceCommand::Turn);
        }
        let (camera, frame) = session.step(CAPTURE_DT);
        let state = frame.state;
        if activities.last().map(String::as_str) != Some(state.activity.code()) {
            activities.push(state.activity.code().to_string());
        }
        max_speed = max_speed.max(state.speed_mps);
        if state.activity == Activity::Walking {
            if walk_start.is_none() {
                walk_start = Some((session.time_s, state.position));
            }
            walk_end = Some((session.time_s, state.position));
            if state.position.z + 1e-4 < last_walk_z {
                z_monotonic = false;
            }
            last_walk_z = state.position.z;
            walk_raw_y.push(frame.anchors.head_center.y);
            walk_smooth_y.push(camera.target.y);
            let dx = camera.target.x - state.position.x;
            let dz = camera.target.z - state.position.z;
            max_track_error = max_track_error.max((dx * dx + dz * dz).sqrt());
        }
        if state.activity == Activity::Turning {
            if turn_start.is_none() {
                turn_start = Some((session.time_s, state.heading_yaw));
            }
            turn_end = Some(state.heading_yaw);
        }
        if (step + 1) % capture_every == 0 {
            let record = session.capture(&format!("gait-{:03}", files.len()))?;
            files.push(record["file"].as_str().unwrap_or_default().to_string());
        }
    }
    let sheet_files: Vec<String> = files.iter().step_by(3).cloned().collect();
    let sheet = contact_sheet(session, "sheet-gait", &sheet_files, 4, 300)?;
    let p2p = |values: &[f32]| -> f32 {
        if values.len() < 2 {
            0.0
        } else {
            let max = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let min = values.iter().copied().fold(f32::INFINITY, f32::min);
            max - min
        }
    };
    let raw_p2p = p2p(&walk_raw_y);
    let smooth_p2p = p2p(&walk_smooth_y);
    let travelled = match (walk_start, walk_end) {
        (Some((_, start)), Some((_, end))) => (end - start).length(),
        _ => 0.0,
    };
    let turn_delta_deg = match (turn_start, turn_end) {
        (Some((_, start)), Some(end)) => {
            let mut delta = end - start;
            while delta > std::f32::consts::PI {
                delta -= std::f32::consts::TAU;
            }
            while delta < -std::f32::consts::PI {
                delta += std::f32::consts::TAU;
            }
            delta.to_degrees()
        }
        _ => 0.0,
    };
    Ok(json!({
        "activities": activities,
        "walk": {
            "start_time_s": walk_start.map(|v| round(v.0, 3)),
            "end_time_s": walk_end.map(|v| round(v.0, 3)),
            "travelled_m": round(travelled, 3),
            "max_speed_mps": round(max_speed, 3),
            "z_monotonic": z_monotonic,
            "head_center_y_p2p_m": round(raw_p2p, 4),
            "camera_target_y_p2p_m": round(smooth_p2p, 4),
            "camera_target_y_filter_ratio": if raw_p2p > 1e-6 {
                json!(round(smooth_p2p / raw_p2p, 3))
            } else {
                Value::Null
            },
            "camera_xz_track_error_max_m": round(max_track_error, 4),
        },
        "turn": {
            "start_time_s": turn_start.map(|v| round(v.0, 3)),
            "delta_deg": round(turn_delta_deg, 1),
        },
        "frames": files.len(),
        "sheet": sheet,
    }))
}

fn scenario_wave(session: &mut Session) -> Result<Value> {
    session.scenario = "wave".into();
    session.reset_show();
    session.director.set_tracking(TrackingMode::Follow);
    session.director.set_shot(ShotSize::Medium);
    session.advance(0.8);
    let mut files = Vec::new();
    let total_steps = 210usize; // 3.5 s
    let wave_cmd = 20usize;
    let capture_every = 8usize;
    let mut rest_gap: Option<f32> = None;
    let mut max_gap = f32::NEG_INFINITY;
    let mut max_gap_head_y = 0.0f32;
    let mut max_hand_y = f32::NEG_INFINITY;
    let mut max_wave_amount = 0.0f32;
    let mut activities: Vec<String> = Vec::new();
    for step in 0..total_steps {
        if step == wave_cmd {
            session.performance.command(PerformanceCommand::Wave);
        }
        let (_, frame) = session.step(CAPTURE_DT);
        let state = frame.state;
        if activities.last().map(String::as_str) != Some(state.activity.code()) {
            activities.push(state.activity.code().to_string());
        }
        let gap = frame.anchors.right_hand.y - frame.anchors.head_center.y;
        if state.activity == Activity::Idle && state.wave_amount <= 1e-4 && rest_gap.is_none() {
            rest_gap = Some(gap);
        }
        max_wave_amount = max_wave_amount.max(state.wave_amount);
        max_hand_y = max_hand_y.max(frame.anchors.right_hand.y);
        if gap > max_gap {
            max_gap = gap;
            max_gap_head_y = frame.anchors.head_center.y;
        }
        if (step + 1) % capture_every == 0 {
            let record = session.capture(&format!("wave-{:03}", files.len()))?;
            files.push(record["file"].as_str().unwrap_or_default().to_string());
        }
    }
    let sheet_files: Vec<String> = files.iter().step_by(2).cloned().collect();
    let sheet = contact_sheet(session, "sheet-wave", &sheet_files, 4, 300)?;
    Ok(json!({
        "activities": activities,
        "rest_hand_minus_head_m": rest_gap.map(|value| round(value, 4)),
        "max_hand_minus_head_m": round(max_gap, 4),
        "max_hand_height_m": round(max_hand_y, 4),
        "head_center_y_at_peak_m": round(max_gap_head_y, 4),
        "max_wave_amount": round(max_wave_amount, 3),
        "frames": files.len(),
        "sheet": sheet,
    }))
}

fn scenario_orbit(session: &mut Session) -> Result<Value> {
    session.scenario = "orbit".into();
    session.reset_show();
    session.director.set_tracking(TrackingMode::Orbit);
    session.director.set_shot(ShotSize::Full);
    session.advance(0.5);
    session.performance.command(PerformanceCommand::Walk);
    let mut files = Vec::new();
    let total_steps = 270usize; // 4.5 s
    let capture_every = 12usize; // 5 fps
    let mut az_start: Option<f32> = None;
    let mut prev_az: Option<f32> = None;
    let mut sweep = 0.0f32;
    let mut max_centre_error = 0.0f32;
    let mut min_distance = f32::INFINITY;
    let mut max_distance = 0.0f32;
    let mut start_root = Vec3::ZERO;
    let mut end_root = Vec3::ZERO;
    let mut walk_raw_y: Vec<f32> = Vec::new();
    let mut smooth_y: Vec<f32> = Vec::new();
    for step in 0..total_steps {
        let (camera, frame) = session.step(CAPTURE_DT);
        if az_start.is_none() {
            az_start = Some(camera.azimuth_deg);
            start_root = frame.state.position;
        }
        if let Some(previous) = prev_az {
            let mut delta = camera.azimuth_deg - previous;
            while delta > 180.0 {
                delta -= 360.0;
            }
            while delta < -180.0 {
                delta += 360.0;
            }
            sweep += delta;
        }
        prev_az = Some(camera.azimuth_deg);
        end_root = frame.state.position;
        min_distance = min_distance.min(camera.distance);
        max_distance = max_distance.max(camera.distance);
        let dx = camera.target.x - frame.anchors.root.x;
        let dz = camera.target.z - frame.anchors.root.z;
        max_centre_error = max_centre_error.max((dx * dx + dz * dz).sqrt());
        if frame.state.activity == Activity::Walking {
            walk_raw_y.push(frame.anchors.head_center.y);
            smooth_y.push(camera.target.y);
        }
        if (step + 1) % capture_every == 0 {
            let record = session.capture(&format!("orbit-{:03}", files.len()))?;
            files.push(record["file"].as_str().unwrap_or_default().to_string());
        }
    }
    let sheet_files: Vec<String> = files.iter().step_by(2).cloned().collect();
    let sheet = contact_sheet(session, "sheet-orbit", &sheet_files, 4, 300)?;
    let p2p = |values: &[f32]| -> f32 {
        if values.len() < 2 {
            0.0
        } else {
            values.iter().copied().fold(f32::NEG_INFINITY, f32::max)
                - values.iter().copied().fold(f32::INFINITY, f32::min)
        }
    };
    Ok(json!({
        "duration_s": round(session.time_s, 3),
        "azimuth_start_deg": az_start.map(|value| round(value, 2)),
        "azimuth_end_deg": prev_az.map(|value| round(value, 2)),
        "azimuth_sweep_deg": round(sweep, 2),
        "centre_xz_error_max_m": round(max_centre_error, 4),
        "travelled_m": round((end_root - start_root).length(), 3),
        "camera_distance_min_m": round(min_distance, 3),
        "camera_distance_max_m": round(max_distance, 3),
        "head_center_y_p2p_m": round(p2p(&walk_raw_y), 4),
        "camera_target_y_p2p_m": round(p2p(&smooth_y), 4),
        "frames": files.len(),
        "sheet": sheet,
    }))
}

fn scenario_transition(session: &mut Session) -> Result<Value> {
    session.scenario = "transition".into();
    session.reset_show();
    session.director.set_tracking(TrackingMode::Follow);
    session.director.set_shot(ShotSize::Full);
    session.advance(0.6);
    let mut files = Vec::new();
    let total_steps = 240usize; // 4.0 s
    let capture_every = 8usize; // 7.5 fps
    let mut activities: Vec<String> = Vec::new();
    let mut z_monotonic = true;
    let mut last_z = f32::NEG_INFINITY;
    let mut prev_camera: Option<Vec3> = None;
    let mut max_camera_step = 0.0f32;
    let mut distance_at_reselect: Option<f32> = None;
    let mut shot_changes: Vec<Value> = Vec::new();
    for step in 0..total_steps {
        match step {
            0 => {
                session.performance.command(PerformanceCommand::Walk);
                shot_changes.push(json!({"step": step, "time_s": round(session.time_s, 3), "shot": "medium", "note": "开始前进"}));
            }
            48 => {
                session.director.set_shot(ShotSize::CloseUp);
                shot_changes.push(json!({"step": step, "time_s": round(session.time_s, 3), "shot": "close_up", "note": "切特写"}));
            }
            90 => {
                distance_at_reselect = Some(session.director.camera().distance);
                session.director.set_shot(ShotSize::Wide);
                shot_changes.push(json!({"step": step, "time_s": round(session.time_s, 3), "shot": "wide", "note": "过渡中改选远景"}));
            }
            168 => {
                session.director.set_shot(ShotSize::Medium);
                shot_changes.push(json!({"step": step, "time_s": round(session.time_s, 3), "shot": "medium", "note": "行走中再切近景"}));
            }
            _ => {}
        }
        let (camera, frame) = session.step(CAPTURE_DT);
        let state = frame.state;
        if activities.last().map(String::as_str) != Some(state.activity.code()) {
            activities.push(state.activity.code().to_string());
        }
        if state.position.z + 1e-4 < last_z {
            z_monotonic = false;
        }
        last_z = state.position.z;
        if let Some(previous) = prev_camera {
            max_camera_step = max_camera_step.max((camera.position - previous).length());
        }
        prev_camera = Some(camera.position);
        if (step + 1) % capture_every == 0 {
            let record = session.capture(&format!("transition-{:03}", files.len()))?;
            files.push(record["file"].as_str().unwrap_or_default().to_string());
        }
    }
    let sheet_files: Vec<String> = files.iter().step_by(2).cloned().collect();
    let sheet = contact_sheet(session, "sheet-transition", &sheet_files, 4, 300)?;
    let final_record = session.records.last().cloned().unwrap_or(Value::Null);
    let final_camera = session.director.camera();
    Ok(json!({
        "activities": activities,
        "z_monotonic_while_walking": z_monotonic,
        "camera_position_step_max_m": round(max_camera_step, 4),
        "distance_at_reselect_m": distance_at_reselect.map(|value| round(value, 3)),
        "distance_at_end_m": round(final_camera.distance, 3),
        "shot_changes": shot_changes,
        "final_metrics": final_record["metrics"].clone(),
        "frames": files.len(),
        "sheet": sheet,
    }))
}

#[allow(clippy::too_many_arguments)]
fn lighting_variant(
    session: &mut Session,
    name: &str,
    base: &StageLighting,
    edit: impl FnOnce(&mut StageLighting),
    files: &mut Vec<String>,
    rows: &mut Vec<Value>,
) -> Result<()> {
    session.lighting = base.clone();
    edit(&mut session.lighting);
    let record = session.capture(name)?;
    let image = &record["image"];
    rows.push(json!({
        "name": name,
        "file": record["file"],
        "mean_luma": image["mean_luma"],
        "warm_fraction": image["warm_fraction"],
        "bright_fraction": image["bright_fraction"],
        "top_mean_luma": image["top_mean_luma"],
        "key_enabled": session.lighting.key_enabled,
        "fill_enabled": session.lighting.fill_enabled,
        "key_intensity": round(session.lighting.key_intensity, 2),
        "fill_intensity": round(session.lighting.fill_intensity, 2),
    }));
    files.push(record["file"].as_str().unwrap_or_default().to_string());
    Ok(())
}

fn scenario_lighting(session: &mut Session) -> Result<Value> {
    session.scenario = "lighting".into();
    session.reset_show();
    session.director.set_tracking(TrackingMode::Follow);
    session.director.set_shot(ShotSize::Medium);
    session.advance(2.4);
    let base = session.lighting.clone();
    let mut files = Vec::new();
    let mut rows = Vec::new();
    lighting_variant(
        session,
        "light-default",
        &base,
        |_| {},
        &mut files,
        &mut rows,
    )?;
    lighting_variant(
        session,
        "light-key-off",
        &base,
        |lighting| lighting.key_enabled = false,
        &mut files,
        &mut rows,
    )?;
    lighting_variant(
        session,
        "light-key-low",
        &base,
        |lighting| {
            lighting.key_intensity = 0.6;
        },
        &mut files,
        &mut rows,
    )?;
    lighting_variant(
        session,
        "light-key-high",
        &base,
        |lighting| {
            lighting.key_intensity = 2.8;
        },
        &mut files,
        &mut rows,
    )?;
    lighting_variant(
        session,
        "light-key-side",
        &base,
        |lighting| {
            lighting.key_azimuth_deg = -68.0;
            lighting.key_elevation_deg = 36.0;
            lighting.key_intensity = 2.0;
        },
        &mut files,
        &mut rows,
    )?;
    lighting_variant(
        session,
        "light-fill-off",
        &base,
        |lighting| lighting.fill_enabled = false,
        &mut files,
        &mut rows,
    )?;
    lighting_variant(
        session,
        "light-fill-warm",
        &base,
        |lighting| {
            lighting.fill_color = [1.0, 0.62, 0.32];
            lighting.fill_intensity = 1.35;
            lighting.fill_azimuth_deg = 52.0;
        },
        &mut files,
        &mut rows,
    )?;
    lighting_variant(
        session,
        "light-background-dim",
        &base,
        |lighting| {
            lighting.background_intensity = 0.35;
        },
        &mut files,
        &mut rows,
    )?;
    session.lighting = base;
    let sheet = contact_sheet(session, "sheet-lighting", &files, 3, 360)?;
    Ok(json!({ "variants": rows, "sheet": sheet }))
}

fn timing_summary(timings: &[(f64, f64, f64)]) -> Value {
    if timings.is_empty() {
        return json!({ "count": 0 });
    }
    let mut totals: Vec<f64> = timings.iter().map(|entry| entry.2).collect();
    totals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let encode_mean = timings.iter().map(|entry| entry.0).sum::<f64>() / timings.len() as f64;
    let wait_mean = timings.iter().map(|entry| entry.1).sum::<f64>() / timings.len() as f64;
    let total_mean = totals.iter().sum::<f64>() / totals.len() as f64;
    let pick = |fraction: f64| -> f64 {
        let index = ((totals.len() - 1) as f64 * fraction).round() as usize;
        totals[index]
    };
    json!({
        "count": timings.len(),
        "encode_submit_mean_ms": encode_mean,
        "gpu_wait_mean_ms": wait_mean,
        "total_min_ms": totals[0],
        "total_median_ms": pick(0.5),
        "total_p95_ms": pick(0.95),
        "total_max_ms": totals[totals.len() - 1],
        "total_mean_ms": total_mean,
    })
}

/// 运行全部捕获场景并写出证据文件与 report.json。
pub fn run_capture(options: &CaptureOptions) -> Result<Value> {
    let mut session = Session::new(options)?;
    let backend = &session.renderer.backend;
    let device_json = json!({
        "name": backend.name,
        "backend": backend.backend,
        "device_type": backend.device_type,
        "driver": backend.driver,
        "software": backend.software,
    });
    let character_summary = session.asset.summary().to_json();
    let gpu_stats = session.character.stats.to_json();
    let shots = scenario_shots(&mut session).context("shots 场景失败")?;
    let gait = scenario_gait(&mut session).context("gait 场景失败")?;
    let wave = scenario_wave(&mut session).context("wave 场景失败")?;
    let orbit = scenario_orbit(&mut session).context("orbit 场景失败")?;
    let transition = scenario_transition(&mut session).context("transition 场景失败")?;
    let lighting = scenario_lighting(&mut session).context("lighting 场景失败")?;
    let timings = timing_summary(&session.timings);
    let report = json!({
        "schema": "stage-show-capture-v1",
        "generated_unix_s": SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0),
        "capture": {
            "width": session.width,
            "height": session.height,
            "fixed_dt_s": CAPTURE_DT,
            "frames": session.records.len(),
            "png_files": session.files.len(),
            "output_dir": options.output_dir.display().to_string(),
        },
        "device": device_json,
        "renderer": {
            "shadow_map_size": SHADOW_MAP_SIZE,
            "msaa_samples": SHOW_MSAA_SAMPLES,
            "swapchain_formats": ["Rgba8Unorm", "Bgra8Unorm"],
            "interactive_present": "wgpu SurfaceTexture direct present（交互窗口不读回整帧）",
            "capture_readback": "仅在取证捕获时读回单帧 RGBA8 写 PNG",
        },
        "character": character_summary,
        "gpu_character": gpu_stats,
        "scenarios": {
            "shots": shots,
            "gait": gait,
            "wave": wave,
            "orbit": orbit,
            "transition": transition,
            "lighting": lighting,
        },
        "frame_timing_ms": timings,
        "records": session.records,
    });
    let bytes = serde_json::to_vec_pretty(&report).context("序列化捕获报告失败")?;
    write_atomic(&options.output_dir.join("report.json"), &bytes)?;
    Ok(report)
}
