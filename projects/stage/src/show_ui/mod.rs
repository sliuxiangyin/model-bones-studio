//! 数字人舞台界面入口：参数解析、取证捕获模式与 GPUI 实时窗口启动。

pub mod app;
pub mod native;
pub mod view;

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use stage::show::capture::{self, CaptureOptions};

pub use app::ShowApp;

/// 启动失败：参数问题退出码 2，运行错误退出码 1。
#[derive(Debug)]
pub enum StartError {
    Usage(String),
    Runtime(anyhow::Error),
}

/// 命令行帮助。
pub const USAGE: &str = "\
stage-show — 数字人舞台（GPUI 外围控件 + Win32 子窗口 wgpu 直接呈现）

实时窗口：
  stage-show [选项]
  --character <glb>       角色 GLB（默认 assets/characters/mannequin/AnimationLibrary.glb）
  --idle-clip <name>      待机片段名（默认自动选择 Idle 类）
  --walk-clip <name>      行走片段名（默认自动选择 Walk 类）
  --walk-speed <m/s>      行走速度覆盖（默认从片段估计）
  --target-height <m>     目标身高（默认 1.75）
  --size <W>x<H>          窗口初始大小（默认 1280x820）
  --demo                  播放内置演示脚本（动作/景别/运镜/灯光）
  --auto-exit <secs>      运行指定秒数后自动退出（用于实机证据）
  --evidence-dir <dir>    写出 live-report.json（呈现帧数、帧耗时、采样）

取证捕获（不开窗口，固定步长输出 PNG 帧、联系表与 report.json）：
  stage-show --capture <dir> [--capture-width <px>] [--capture-height <px>]
  --character / --idle-clip / --walk-clip / --walk-speed / --target-height 同样适用
  --help                  显示本帮助
";

/// 实时窗口启动配置。
#[derive(Debug, Clone)]
pub struct LiveConfig {
    pub character_path: Option<PathBuf>,
    pub idle_clip: Option<String>,
    pub walk_clip: Option<String>,
    pub walk_speed_override_mps: Option<f32>,
    pub target_height_m: Option<f32>,
    pub width: u32,
    pub height: u32,
    pub demo: bool,
    pub auto_exit: Option<f32>,
    pub evidence_dir: Option<PathBuf>,
}

#[derive(Debug)]
enum Parsed {
    Help,
    Live(LiveConfig),
    Capture(CaptureOptions),
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("参数 {flag} 缺少取值"))
}

fn parse_f32(value: &str, flag: &str) -> Result<f32, String> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|parsed| parsed.is_finite())
        .ok_or_else(|| format!("参数 {flag} 需要有限数字，收到 {value:?}"))
}

fn parse_u32(value: &str, flag: &str) -> Result<u32, String> {
    value
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("参数 {flag} 需要非负整数，收到 {value:?}"))
}

fn parse_size(value: &str) -> Result<(u32, u32), String> {
    let (width, height) = value
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("--size 需要 WxH 形式，收到 {value:?}"))?;
    let width = parse_u32(width, "--size")?;
    let height = parse_u32(height, "--size")?;
    if width < 640 || height < 480 {
        return Err(format!("--size 至少为 640x480，收到 {width}x{height}"));
    }
    Ok((width, height))
}

fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut character: Option<PathBuf> = None;
    let mut idle_clip: Option<String> = None;
    let mut walk_clip: Option<String> = None;
    let mut walk_speed: Option<f32> = None;
    let mut target_height: Option<f32> = None;
    let mut size: Option<(u32, u32)> = None;
    let mut demo = false;
    let mut auto_exit = None;
    let mut evidence_dir: Option<PathBuf> = None;
    let mut capture_dir: Option<PathBuf> = None;
    let mut capture_width: Option<u32> = None;
    let mut capture_height: Option<u32> = None;
    let mut index = 0usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--help" | "-h" => return Ok(Parsed::Help),
            "--character" => {
                let value = take_value(args, &mut index, flag)?;
                character = Some(PathBuf::from(value));
            }
            "--idle-clip" => idle_clip = Some(take_value(args, &mut index, flag)?),
            "--walk-clip" => walk_clip = Some(take_value(args, &mut index, flag)?),
            "--walk-speed" => {
                let value = take_value(args, &mut index, flag)?;
                let speed = parse_f32(&value, flag)?;
                if speed <= 0.05 || speed > 10.0 {
                    return Err(format!("--walk-speed 需在 0.05..=10 m/s，收到 {speed}"));
                }
                walk_speed = Some(speed);
            }
            "--target-height" => {
                let value = take_value(args, &mut index, flag)?;
                let height = parse_f32(&value, flag)?;
                if height < 0.3 || height > 4.0 {
                    return Err(format!("--target-height 需在 0.3..=4 m，收到 {height}"));
                }
                target_height = Some(height);
            }
            "--size" => size = Some(parse_size(&take_value(args, &mut index, flag)?)?),
            "--demo" => demo = true,
            "--auto-exit" => {
                let value = take_value(args, &mut index, flag)?;
                let seconds = parse_f32(&value, flag)?;
                if seconds < 0.5 || seconds > 3600.0 {
                    return Err(format!("--auto-exit 需在 0.5..=3600 秒，收到 {seconds}"));
                }
                auto_exit = Some(seconds);
            }
            "--evidence-dir" => {
                evidence_dir = Some(PathBuf::from(take_value(args, &mut index, flag)?));
            }
            "--capture" => {
                capture_dir = Some(PathBuf::from(take_value(args, &mut index, flag)?));
            }
            "--capture-width" => {
                let value = take_value(args, &mut index, flag)?;
                capture_width = Some(parse_u32(&value, flag)?);
            }
            "--capture-height" => {
                let value = take_value(args, &mut index, flag)?;
                capture_height = Some(parse_u32(&value, flag)?);
            }
            other => return Err(format!("未知参数：{other}")),
        }
        index += 1;
    }
    if let Some(dir) = capture_dir {
        if demo || auto_exit.is_some() || evidence_dir.is_some() || size.is_some() {
            return Err("--capture 模式不接受 --demo/--auto-exit/--evidence-dir/--size".into());
        }
        let mut options = CaptureOptions::new(dir);
        options.character_path = character;
        options.idle_clip = idle_clip;
        options.walk_clip = walk_clip;
        options.walk_speed_override_mps = walk_speed;
        options.target_height_m = target_height;
        if let Some(width) = capture_width {
            if width < 64 || width > 4096 {
                return Err(format!("--capture-width 需在 64..=4096，收到 {width}"));
            }
            options.width = width;
        }
        if let Some(height) = capture_height {
            if height < 64 || height > 4096 {
                return Err(format!("--capture-height 需在 64..=4096，收到 {height}"));
            }
            options.height = height;
        }
        return Ok(Parsed::Capture(options));
    }
    if capture_width.is_some() || capture_height.is_some() {
        return Err("--capture-width/--capture-height 只能与 --capture 一起使用".into());
    }
    let (width, height) = size.unwrap_or((1280, 820));
    Ok(Parsed::Live(LiveConfig {
        character_path: character,
        idle_clip,
        walk_clip,
        walk_speed_override_mps: walk_speed,
        target_height_m: target_height,
        width,
        height,
        demo,
        auto_exit,
        evidence_dir,
    }))
}

/// 解析参数并执行对应模式。
pub fn run_from_args(args: Vec<String>) -> Result<(), StartError> {
    match parse_args(&args).map_err(StartError::Usage)? {
        Parsed::Help => {
            println!("{USAGE}");
            Ok(())
        }
        Parsed::Capture(options) => {
            let report = capture::run_capture(&options).map_err(StartError::Runtime)?;
            print_capture_summary(&report);
            Ok(())
        }
        Parsed::Live(config) => launch(config).map_err(StartError::Runtime),
    }
}

fn launch(config: LiveConfig) -> anyhow::Result<()> {
    let (width, height) = (config.width as f32, config.height as f32);
    let slot = Rc::new(RefCell::new(Some(config)));
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            let mut options = WindowOptions::default();
            options.window_min_size = Some(size(px(980.), px(680.)));
            options.window_bounds = Some(WindowBounds::centered(
                None,
                size(px(width), px(height)),
                cx,
            ));
            options.titlebar = Some(TitlebarOptions {
                title: Some("数字人舞台 — Stage Show".into()),
                ..Default::default()
            });
            let slot = Rc::clone(&slot);
            gpui_kit::open_window(options, cx, move |window, cx| {
                let config = slot
                    .borrow_mut()
                    .take()
                    .expect("窗口只创建一次，配置已被取走");
                cx.new(|cx| ShowApp::new(window, cx, config))
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}

fn number(value: &serde_json::Value) -> f64 {
    value.as_f64().unwrap_or(0.0)
}

fn print_capture_summary(report: &serde_json::Value) {
    let device = &report["device"];
    println!(
        "设备：{}（{} · {}，驱动 {}，software={}）",
        device["name"].as_str().unwrap_or("?"),
        device["backend"].as_str().unwrap_or("?"),
        device["device_type"].as_str().unwrap_or("?"),
        device["driver"].as_str().unwrap_or("?"),
        device["software"].as_bool().unwrap_or(false)
    );
    let capture = &report["capture"];
    println!(
        "捕获：{}x{}，固定步长 {:.4}s，共 {} 帧 PNG，输出目录 {}",
        capture["width"],
        capture["height"],
        number(&capture["fixed_dt_s"]),
        capture["png_files"],
        capture["output_dir"].as_str().unwrap_or("?")
    );
    let character = &report["character"];
    println!(
        "角色：{} · {} 关节 · {} 顶点 · {} 三角形 · 待机 {} / 行走 {} · 身高 {:.2}m · 行走速度 {:.3} m/s",
        character["name"].as_str().unwrap_or("?"),
        character["joints"],
        character["vertices"],
        character["triangles"],
        character["idle_clip"].as_str().unwrap_or("无"),
        character["walk_clip"].as_str().unwrap_or("?"),
        number(&character["height_world_m"]),
        number(&character["walk_speed_world_mps"])
    );
    let scenarios = &report["scenarios"];
    if let Some(shots) = scenarios["shots"]["shots"].as_array() {
        for row in shots {
            println!(
                "景别 {}：距离 {:.2}m · head_fill {} · body_fill {} · torso_fill {} · all_in_frame {}",
                row["shot"].as_str().unwrap_or("?"),
                number(&row["distance_m"]),
                row["head_fill"],
                row["body_fill"],
                row["torso_fill"],
                row["all_in_frame"]
            );
        }
    }
    let gait = &scenarios["gait"];
    println!(
        "步态：活动序列 {} · 行走位移 {:.2}m · 最大速度 {:.2} m/s · z 单调 {} · 头部起伏 {:.4}m → 相机目标起伏 {:.4}m（比值 {}）· 水平跟踪误差 {:.4}m · 转身 {:.1}°",
        gait["activities"],
        number(&gait["walk"]["travelled_m"]),
        number(&gait["walk"]["max_speed_mps"]),
        gait["walk"]["z_monotonic"],
        number(&gait["walk"]["head_center_y_p2p_m"]),
        number(&gait["walk"]["camera_target_y_p2p_m"]),
        gait["walk"]["camera_target_y_filter_ratio"],
        number(&gait["walk"]["camera_xz_track_error_max_m"]),
        number(&gait["turn"]["delta_deg"])
    );
    let wave = &scenarios["wave"];
    println!(
        "挥手：活动序列 {} · 手-头高度差 静止 {}m → 最大 {}m · 最高手位 {:.2}m · 最大波幅 {:.2}",
        wave["activities"],
        wave["rest_hand_minus_head_m"],
        wave["max_hand_minus_head_m"],
        number(&wave["max_hand_height_m"]),
        number(&wave["max_wave_amount"])
    );
    let orbit = &scenarios["orbit"];
    println!(
        "环绕：扫过 {:.1}° · 中心水平误差最大 {:.4}m · 行走 {:.2}m · 距离 {:.2}..{:.2}m · 头部起伏 {:.4}m → 相机目标起伏 {:.4}m",
        number(&orbit["azimuth_sweep_deg"]),
        number(&orbit["centre_xz_error_max_m"]),
        number(&orbit["travelled_m"]),
        number(&orbit["camera_distance_min_m"]),
        number(&orbit["camera_distance_max_m"]),
        number(&orbit["head_center_y_p2p_m"]),
        number(&orbit["camera_target_y_p2p_m"])
    );
    let transition = &scenarios["transition"];
    println!(
        "过渡改选：活动序列 {} · z 单调 {} · 改选时距离 {}m · 结束距离 {:.2}m · 相机单帧最大位移 {:.3}m",
        transition["activities"],
        transition["z_monotonic_while_walking"],
        transition["distance_at_reselect_m"],
        number(&transition["distance_at_end_m"]),
        number(&transition["camera_position_step_max_m"])
    );
    if let Some(variants) = scenarios["lighting"]["variants"].as_array() {
        let means: Vec<String> = variants
            .iter()
            .map(|row| {
                format!(
                    "{}={:.1}",
                    row["name"].as_str().unwrap_or("?"),
                    number(&row["mean_luma"])
                )
            })
            .collect();
        println!("灯光对比（平均亮度）：{}", means.join("，"));
    }
    let timing = &report["frame_timing_ms"];
    println!(
        "捕获帧耗时：中位 {:.2}ms · P95 {:.2}ms · 最大 {:.2}ms（编码提交均值 {:.2}ms，GPU 等待均值 {:.2}ms）",
        number(&timing["total_median_ms"]),
        number(&timing["total_p95_ms"]),
        number(&timing["total_max_ms"]),
        number(&timing["encode_submit_mean_ms"]),
        number(&timing["gpu_wait_mean_ms"])
    );
    if let Some(dir) = capture["output_dir"].as_str() {
        println!("报告：{dir}/report.json");
    }
}

#[cfg(test)]
mod tests {
    use super::{Parsed, parse_args};

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn parses_help_and_unknown_flags() {
        assert!(matches!(parse_args(&args(&["--help"])), Ok(Parsed::Help)));
        let error = parse_args(&args(&["--nope"])).unwrap_err();
        assert!(error.contains("未知参数"), "{error}");
        let error = parse_args(&args(&["--size"])).unwrap_err();
        assert!(error.contains("缺少取值"), "{error}");
    }

    #[test]
    fn parses_capture_mode_with_defaults() {
        let parsed = parse_args(&args(&["--capture", "out/dir"])).unwrap();
        let Parsed::Capture(options) = parsed else {
            panic!("应进入捕获模式");
        };
        assert_eq!(options.output_dir.to_string_lossy(), "out/dir");
        assert_eq!(options.width, 800);
        assert_eq!(options.height, 450);
        assert!(options.character_path.is_none());
        let error = parse_args(&args(&["--capture", "out", "--demo"])).unwrap_err();
        assert!(error.contains("--capture"), "{error}");
        let error = parse_args(&args(&["--capture-width", "900"])).unwrap_err();
        assert!(error.contains("--capture"), "{error}");
    }

    #[test]
    fn parses_live_mode_options() {
        let parsed = parse_args(&args(&[
            "--character",
            "hero.glb",
            "--walk-clip",
            "Walk_Custom",
            "--walk-speed",
            "1.25",
            "--target-height",
            "1.8",
            "--size",
            "1280x820",
            "--demo",
            "--auto-exit",
            "12.5",
            "--evidence-dir",
            "evidence",
        ]))
        .unwrap();
        let Parsed::Live(config) = parsed else {
            panic!("应进入实时窗口模式");
        };
        assert_eq!(config.character_path.unwrap().to_string_lossy(), "hero.glb");
        assert_eq!(config.walk_clip.as_deref(), Some("Walk_Custom"));
        assert_eq!(config.walk_speed_override_mps, Some(1.25));
        assert_eq!(config.target_height_m, Some(1.8));
        assert_eq!((config.width, config.height), (1280, 820));
        assert!(config.demo);
        assert_eq!(config.auto_exit, Some(12.5));
        assert_eq!(config.evidence_dir.unwrap().to_string_lossy(), "evidence");
        let error = parse_args(&args(&["--size", "300x200"])).unwrap_err();
        assert!(error.contains("640x480"), "{error}");
        let error = parse_args(&args(&["--walk-speed", "0"])).unwrap_err();
        assert!(error.contains("--walk-speed"), "{error}");
    }
}
