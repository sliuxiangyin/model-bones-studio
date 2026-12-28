use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{bail, Context as _, Result};
use motion_capture::{Detector, DetectorConfig, FrameResult};

const HELP: &str = "\
motion_capture —— 基于 MediaPipe 的实时人体动作 / 手势 / 表情检测（输出 NDJSON）

用法:
  motion_capture [选项]                摄像头实时检测（默认，NDJSON 输出）
  motion_capture --view [选项]         打开实时姿态预览窗口（可选手部/面部叠加）
  motion_capture --image <路径>        单张图片检测（自检 / 离线）
  motion_capture --list                列出可用摄像头

选项:
  --view                   打开预览窗口：P 姿态 / H 手部 / F 面部 / M 镜像 / Esc 退出
  --no-mirror              预览窗口不镜像画面（默认镜像）
  --camera <序号>          摄像头序号，默认 0
  --width <像素>           请求宽度，默认 640
  --height <像素>          请求高度，默认 480
  --max-frames <n>         处理 n 帧后退出，默认 0 = 不限
  --max-seconds <秒>       运行指定秒数后退出，默认 0 = 不限
  --fps <n>                限制处理帧率，默认 0 = 不限
  --output <路径>          NDJSON 写入文件，默认写到 stdout
  --no-pose                不运行人体姿态（33 点）
  --no-hands               不运行手部（21 点 × 2 手）
  --no-faces               不运行面部（478 点 + 表情 blendshapes）
  --min-confidence <0..1>  检测/跟踪置信度阈值，默认 0.5
  --pose-model <路径>      覆盖 pose_landmarker 模型
  --face-model <路径>      覆盖 face_landmarker 模型
  --hand-model <路径>      覆盖 hand_landmarker 模型
  --quiet                  不在 stderr 输出进度
  -h, --help               显示本帮助

输出: 每帧一行紧凑 JSON（FrameResult），字段见 src/schema.rs。
";

struct Args {
    image: Option<PathBuf>,
    list: bool,
    view: bool,
    mirror: bool,
    camera: u32,
    width: u32,
    height: u32,
    max_frames: u64,
    max_seconds: f64,
    fps: f64,
    output: Option<PathBuf>,
    enable_pose: bool,
    enable_hands: bool,
    enable_faces: bool,
    min_confidence: f32,
    pose_model: Option<PathBuf>,
    face_model: Option<PathBuf>,
    hand_model: Option<PathBuf>,
    quiet: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            image: None,
            list: false,
            view: false,
            mirror: true,
            camera: 0,
            width: 640,
            height: 480,
            max_frames: 0,
            max_seconds: 0.0,
            fps: 0.0,
            output: None,
            enable_pose: true,
            enable_hands: true,
            enable_faces: true,
            min_confidence: 0.5,
            pose_model: None,
            face_model: None,
            hand_model: None,
            quiet: false,
        }
    }
}

fn parse_args() -> Result<Option<Args>> {
    let mut args = Args::default();
    let mut iter = std::env::args().skip(1);
    while let Some(flag) = iter.next() {
        let mut take = |name: &str| -> Result<String> {
            iter.next().with_context(|| format!("{name} 缺少参数值"))
        };
        match flag.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "--list" => args.list = true,
            "--view" => args.view = true,
            "--no-mirror" => args.mirror = false,
            "--image" => args.image = Some(PathBuf::from(take("--image")?)),
            "--camera" => args.camera = take("--camera")?.parse().context("--camera 需要非负整数")?,
            "--width" => args.width = take("--width")?.parse().context("--width 需要正整数")?,
            "--height" => args.height = take("--height")?.parse().context("--height 需要正整数")?,
            "--max-frames" => args.max_frames = take("--max-frames")?.parse().context("--max-frames 需要正整数")?,
            "--max-seconds" => args.max_seconds = take("--max-seconds")?.parse().context("--max-seconds 需要数字")?,
            "--fps" => args.fps = take("--fps")?.parse().context("--fps 需要数字")?,
            "--output" => args.output = Some(PathBuf::from(take("--output")?)),
            "--no-pose" => args.enable_pose = false,
            "--no-hands" => args.enable_hands = false,
            "--no-faces" => args.enable_faces = false,
            "--min-confidence" => args.min_confidence = take("--min-confidence")?.parse().context("--min-confidence 需要 0..1 之间的小数")?,
            "--pose-model" => args.pose_model = Some(PathBuf::from(take("--pose-model")?)),
            "--face-model" => args.face_model = Some(PathBuf::from(take("--face-model")?)),
            "--hand-model" => args.hand_model = Some(PathBuf::from(take("--hand-model")?)),
            "--quiet" => args.quiet = true,
            other => bail!("未知参数 `{other}`，使用 --help 查看用法"),
        }
    }
    Ok(Some(args))
}

fn build_config(args: &Args) -> Result<DetectorConfig> {
    let mut config = DetectorConfig::from_bundled_models()?;
    config.enable_pose = args.enable_pose;
    config.enable_hands = args.enable_hands;
    config.enable_faces = args.enable_faces;
    config.min_confidence = args.min_confidence;
    if let Some(path) = &args.pose_model {
        config.pose_model = path.clone();
    }
    if let Some(path) = &args.face_model {
        config.face_model = path.clone();
    }
    if let Some(path) = &args.hand_model {
        config.hand_model = path.clone();
    }
    Ok(config)
}

fn write_frame(writer: &mut dyn Write, result: &FrameResult) -> Result<()> {
    serde_json::to_writer(&mut *writer, result).context("序列化帧结果失败")?;
    writer.write_all(b"\n")?;
    writer.flush()?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("motion_capture: {err:#}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<()> {
    let Some(args) = parse_args()? else { return Ok(()) };

    if args.list {
        #[cfg(feature = "camera")]
        {
            let cameras = motion_capture::camera::list_cameras()?;
            if cameras.is_empty() {
                println!("(未发现摄像头)");
            } else {
                for camera in cameras {
                    println!("{camera}");
                }
            }
            return Ok(());
        }
        #[cfg(not(feature = "camera"))]
        bail!("camera feature 未启用，无法列出摄像头");
    }

    let config = build_config(&args)?;
    let mut writer: Box<dyn Write> = match &args.output {
        Some(path) => Box::new(BufWriter::new(
            File::create(path).with_context(|| format!("无法创建输出文件 {}", path.display()))?,
        )),
        None => Box::new(BufWriter::new(std::io::stdout())),
    };
    let mut detector = Detector::new(config).context("初始化 MediaPipe 检测器失败")?;

    if let Some(image_path) = &args.image {
        if args.view {
            bail!("--view 仅用于摄像头模式，不能与 --image 同时使用");
        }
        let image = image::open(image_path)
            .with_context(|| format!("无法读取图片 {}", image_path.display()))?
            .to_rgba8();
        let (width, height) = image.dimensions();
        let started = Instant::now();
        let result = detector.detect(image.as_raw(), width, height, 0)?;
        write_frame(writer.as_mut(), &result)?;
        if !args.quiet {
            eprintln!(
                "{}: {width}x{height} 推理 {:.1} ms，pose={} hands={} faces={}",
                image_path.display(),
                started.elapsed().as_secs_f64() * 1000.0,
                result.poses.len(),
                result.hands.len(),
                result.faces.len()
            );
        }
        return Ok(());
    }

    #[cfg(not(all(windows, feature = "camera")))]
    if args.view {
        bail!("--view 需要 Windows 且启用 camera feature");
    }

    #[cfg(all(windows, feature = "camera"))]
    if args.view {
        let params = motion_capture::view::ViewParams {
            camera_index: args.camera,
            width: args.width,
            height: args.height,
            mirror: args.mirror,
            show_pose: args.enable_pose,
            show_hands: args.enable_hands,
            show_faces: args.enable_faces,
            max_frames: args.max_frames,
            max_seconds: args.max_seconds,
            fps: args.fps,
            quiet: args.quiet,
        };
        // Only record NDJSON when --output is given; otherwise stdout stays clean.
        let recorder: Option<&mut dyn Write> = if args.output.is_some() {
            Some(writer.as_mut())
        } else {
            None
        };
        return motion_capture::view::run(&mut detector, params, recorder);
    }

    #[cfg(not(feature = "camera"))]
    {
        let _ = writer;
        bail!("camera feature 未启用，只能使用 --image 模式");
    }

    #[cfg(feature = "camera")]
    {
        let mut camera = motion_capture::camera::CameraCapture::open(args.camera, args.width, args.height)
            .with_context(|| format!("打开摄像头 {} 失败", args.camera))?;
        let started = Instant::now();
        let mut frames: u64 = 0;
        let mut last_ts: i64 = -1;
        let mut infer_total_ms = 0.0f64;
        let mut last_log = Instant::now();
        loop {
            if args.max_frames > 0 && frames >= args.max_frames {
                break;
            }
            if args.max_seconds > 0.0 && started.elapsed().as_secs_f64() >= args.max_seconds {
                break;
            }
            let loop_start = Instant::now();
            let frame = camera.next_frame()?;
            let timestamp_ms = (started.elapsed().as_millis() as i64).max(last_ts + 1);
            last_ts = timestamp_ms;
            let detect_start = Instant::now();
            let result = detector.detect(&frame.rgba, frame.width, frame.height, timestamp_ms)?;
            let infer_ms = detect_start.elapsed().as_secs_f64() * 1000.0;
            infer_total_ms += infer_ms;
            write_frame(writer.as_mut(), &result)?;
            frames += 1;
            if !args.quiet && last_log.elapsed() >= Duration::from_millis(500) {
                eprintln!(
                    "帧 {frames}: 平均推理 {:.1} ms，pose={} hands={} faces={}",
                    infer_total_ms / frames as f64,
                    result.poses.len(),
                    result.hands.len(),
                    result.faces.len()
                );
                last_log = Instant::now();
            }
            if args.fps > 0.0 {
                let target = Duration::from_secs_f64(1.0 / args.fps);
                if let Some(remaining) = target.checked_sub(loop_start.elapsed()) {
                    std::thread::sleep(remaining);
                }
            }
        }
        if !args.quiet {
            let elapsed = started.elapsed().as_secs_f64();
            let fps = if elapsed > 0.0 { frames as f64 / elapsed } else { 0.0 };
            let avg_ms = if frames > 0 { infer_total_ms / frames as f64 } else { 0.0 };
            eprintln!("结束：{frames} 帧，平均推理 {avg_ms:.1} ms，平均 {fps:.1} fps");
        }
    }
    Ok(())
}
