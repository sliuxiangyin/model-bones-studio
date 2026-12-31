//! 启动参数解析：只校验语法与取值，不打开窗口也不改场景。

use std::path::PathBuf;

use glam::Vec3;
use stage::{
    editor::Mode,
    environment::LocalTimeSample,
    scene::{AssetId, InstanceId, Transform},
};

use super::viewport_bench::BenchOptions;

pub const USAGE: &str = "用法：stage-editor [选项]\n\
\n\
选项：\n\
  --open <场景.json>                      打开 v1 场景文档（不能与资产/实例/父级/变换参数同用）
  --asset <ID>=<路径>                     导入资产（可重复）\n\
  --instance <实例ID>=<资产ID>            创建根实例（可重复）\n\
  --parent <实例ID>=<父实例ID|none>       设置父节点（可重复）\n\
  --set <实例ID>=tx,ty,tz,yaw,sx,sy,sz    设置局部变换，yaw 为绕 +Y 度数（可重复）\n\
  --mode edit|run                         初始模式，默认 edit\n\
  --time <ISO|HH:MM>                      开发固定时刻（仅 --mode edit，不写入场景）\n\
  --size <宽>x<高>                        窗口逻辑像素尺寸，默认 1280x720\n\
  --ui-script <文件>                      步进脚本：每步写 step-XX.ready 并等待 step-XX.go\n\
  --evidence-dir <目录>                   步进协议的 ready/go 目录\n\
  --viewport-bench <报告.json>            真实视口连续运镜专项测量（需 --open，且不能与 --ui-script 同用）\n\
  --bench-warmup-seconds <秒>             视口测量预热时长，默认 3\n\
  --bench-seconds <秒>                    视口测量采样时长，默认 10\n\
  --bench-yaw-dps <度/秒>                 连续环绕偏航速率，默认 60\n\
  --bench-pitch-dps <度/秒>               连续环绕俯仰速率，默认 0\n\
  --bench-timer-ms <毫秒>                 每帧后的定时器等待，默认 1\n\
  --bench-expect-viewport <宽x高>         校验实际视口物理像素（参考 950x820）\n\
  --help                                  打印本用法";

#[derive(Debug, Clone)]
pub struct AssetArg {
    pub id: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct InstanceArg {
    pub id: String,
    pub asset: String,
}

#[derive(Debug, Clone)]
pub struct ParentArg {
    pub id: String,
    pub parent: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SetArg {
    pub id: String,
    pub translation: [f32; 3],
    pub yaw: f32,
    pub scale: [f32; 3],
}

#[derive(Debug, Clone)]
pub struct CliConfig {
    pub open: Option<PathBuf>,
    pub assets: Vec<AssetArg>,
    pub instances: Vec<InstanceArg>,
    pub parents: Vec<ParentArg>,
    pub sets: Vec<SetArg>,
    pub mode: Mode,
    pub size: (f32, f32),
    /// 开发固定时刻；启动时作为 `ViewSetFixedTime` 命令应用，不写入场景。
    pub time: Option<LocalTimeSample>,
    pub script_path: Option<PathBuf>,
    pub evidence_dir: Option<PathBuf>,
    /// 真实视口连续运镜专项测量；None 表示不启用。
    pub viewport_bench: Option<BenchOptions>,
}

pub fn wants_help(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--help" || arg == "-h")
}

pub fn parse_cli(args: &[String]) -> Result<CliConfig, String> {
    let mut config = CliConfig {
        open: None,
        assets: Vec::new(),
        instances: Vec::new(),
        parents: Vec::new(),
        sets: Vec::new(),
        mode: Mode::Edit,
        size: (1280.0, 720.0),
        time: None,
        script_path: None,
        evidence_dir: None,
        viewport_bench: None,
    };
    let mut bench_report: Option<PathBuf> = None;
    let mut bench_warmup: Option<u64> = None;
    let mut bench_sample: Option<u64> = None;
    let mut bench_yaw: Option<f32> = None;
    let mut bench_pitch: Option<f32> = None;
    let mut bench_timer: Option<u64> = None;
    let mut bench_expect: Option<(u32, u32)> = None;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        index += 1;
        let text = take_value(args, &mut index, flag)?;
        match flag {
            "--open" => config.open = Some(PathBuf::from(text)),
            "--asset" => push_asset(&mut config, &text)?,
            "--instance" => push_instance(&mut config, &text)?,
            "--parent" => push_parent(&mut config, &text)?,
            "--set" => parse_set(&mut config, &text)?,
            "--mode" => {
                config.mode = match text.as_str() {
                    "edit" => Mode::Edit,
                    "run" => Mode::Run,
                    _ => return Err(format!("--mode 只能是 edit 或 run，收到 {text:?}")),
                };
            }
            "--time" => {
                if config.time.is_some() {
                    return Err("--time 重复".into());
                }
                let sample = LocalTimeSample::parse(&text)
                    .map_err(|error| format!("--time 时间规格无效：{error:#}"))?;
                config.time = Some(sample);
            }
            "--size" => config.size = parse_size(&text)?,
            "--ui-script" => config.script_path = Some(PathBuf::from(text)),
            "--evidence-dir" => config.evidence_dir = Some(PathBuf::from(text)),
            "--viewport-bench" => {
                if bench_report.is_some() {
                    return Err("--viewport-bench 重复".into());
                }
                if text.trim().is_empty() {
                    return Err("--viewport-bench 不能为空".into());
                }
                bench_report = Some(PathBuf::from(text));
            }
            "--bench-warmup-seconds" => {
                if bench_warmup.is_some() {
                    return Err("--bench-warmup-seconds 重复".into());
                }
                bench_warmup = Some(parse_bench_seconds(&text, flag, true)?);
            }
            "--bench-seconds" => {
                if bench_sample.is_some() {
                    return Err("--bench-seconds 重复".into());
                }
                bench_sample = Some(parse_bench_seconds(&text, flag, false)?);
            }
            "--bench-yaw-dps" => {
                if bench_yaw.is_some() {
                    return Err("--bench-yaw-dps 重复".into());
                }
                bench_yaw = Some(parse_bench_rate(&text, flag)?);
            }
            "--bench-pitch-dps" => {
                if bench_pitch.is_some() {
                    return Err("--bench-pitch-dps 重复".into());
                }
                bench_pitch = Some(parse_bench_rate(&text, flag)?);
            }
            "--bench-timer-ms" => {
                if bench_timer.is_some() {
                    return Err("--bench-timer-ms 重复".into());
                }
                let parsed: u64 = text
                    .parse()
                    .ok()
                    .filter(|value| (1..=1000).contains(value))
                    .ok_or_else(|| {
                        format!("--bench-timer-ms 必须是 1..=1000 的整数，收到 {text:?}")
                    })?;
                bench_timer = Some(parsed);
            }
            "--bench-expect-viewport" => {
                if bench_expect.is_some() {
                    return Err("--bench-expect-viewport 重复".into());
                }
                bench_expect = Some(parse_viewport_px(&text)?);
            }
            other => return Err(format!("未知参数 {other:?}")),
        }
    }
    if config.time.is_some() && config.mode == Mode::Run {
        return Err(
            "--time 仅供开发固定时刻回归，不能与 --mode run 同时使用：运行模式始终取宿主现实时间"
                .into(),
        );
    }
    if config.script_path.is_some() && config.evidence_dir.is_none() {
        return Err("--ui-script 需要同时提供 --evidence-dir".into());
    }
    if config.open.is_some()
        && (!config.assets.is_empty()
            || !config.instances.is_empty()
            || !config.parents.is_empty()
            || !config.sets.is_empty())
    {
        return Err("--open 不能与 --asset/--instance/--parent/--set 同时使用".into());
    }
    let bench_flag_used = bench_warmup.is_some()
        || bench_sample.is_some()
        || bench_yaw.is_some()
        || bench_pitch.is_some()
        || bench_timer.is_some()
        || bench_expect.is_some();
    config.viewport_bench = match bench_report {
        Some(report) => {
            if config.script_path.is_some() {
                return Err("--viewport-bench 不能与 --ui-script 同时使用".into());
            }
            if config.open.is_none() {
                return Err("--viewport-bench 需要配合 --open <场景.json> 使用".into());
            }
            let yaw_rate_dps = bench_yaw.unwrap_or(60.0);
            let pitch_rate_dps = bench_pitch.unwrap_or(0.0);
            if yaw_rate_dps == 0.0 && pitch_rate_dps == 0.0 {
                return Err("--bench-yaw-dps 与 --bench-pitch-dps 不能同时为 0".into());
            }
            Some(BenchOptions {
                report,
                warmup_ms: bench_warmup.unwrap_or(3_000),
                sample_ms: bench_sample.unwrap_or(10_000),
                yaw_rate_dps,
                pitch_rate_dps,
                timer_wait_ms: bench_timer.unwrap_or(1),
                expect_viewport_px: bench_expect,
            })
        }
        None => {
            if bench_flag_used {
                return Err("--bench-* 选项需要同时提供 --viewport-bench <报告.json>".into());
            }
            None
        }
    };
    Ok(config)
}

fn parse_bench_seconds(value: &str, flag: &str, allow_zero: bool) -> Result<u64, String> {
    let seconds: f64 = value
        .parse()
        .ok()
        .filter(|seconds: &f64| seconds.is_finite())
        .ok_or_else(|| format!("{flag} 需要有限数值，收到 {value:?}"))?;
    if seconds < 0.0 || (!allow_zero && seconds <= 0.0) || seconds > 3600.0 {
        let range = if allow_zero { "0..=3600" } else { "(0, 3600]" };
        return Err(format!("{flag} 秒数必须在 {range} 之间，收到 {value:?}"));
    }
    let millis = (seconds * 1000.0).round() as u64;
    if !allow_zero && millis == 0 {
        return Err(format!("{flag} 秒数换算后不足 1 毫秒，收到 {value:?}"));
    }
    Ok(millis)
}

fn parse_bench_rate(value: &str, flag: &str) -> Result<f32, String> {
    let rate: f32 = value
        .parse()
        .ok()
        .filter(|rate: &f32| rate.is_finite())
        .ok_or_else(|| format!("{flag} 需要有限数值，收到 {value:?}"))?;
    if !(-720.0..=720.0).contains(&rate) {
        return Err(format!("{flag} 必须在 -720..=720 度每秒之间，收到 {value:?}"));
    }
    Ok(rate)
}

fn parse_viewport_px(value: &str) -> Result<(u32, u32), String> {
    let lower = value.to_ascii_lowercase();
    let (width_text, height_text) = lower
        .split_once('x')
        .ok_or_else(|| format!("--bench-expect-viewport 需要 <宽>x<高> 形式，收到 {value:?}"))?;
    let width: u32 = width_text
        .parse()
        .map_err(|_| format!("--bench-expect-viewport 宽度无法解析：{value:?}"))?;
    let height: u32 = height_text
        .parse()
        .map_err(|_| format!("--bench-expect-viewport 高度无法解析：{value:?}"))?;
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return Err(format!(
            "--bench-expect-viewport 宽高必须在 1..=16384 之间，收到 {value:?}"
        ));
    }
    Ok((width, height))
}

fn push_asset(config: &mut CliConfig, text: &str) -> Result<(), String> {
    let (id, path) = split_pair(text, "--asset")?;
    AssetId::new(id).map_err(|e| format!("--asset 的 ID 无效：{e:#}"))?;
    config.assets.push(AssetArg {
        id: id.to_string(),
        path: PathBuf::from(path),
    });
    Ok(())
}

fn push_instance(config: &mut CliConfig, text: &str) -> Result<(), String> {
    let (id, asset) = split_pair(text, "--instance")?;
    InstanceId::new(id).map_err(|e| format!("--instance 的实例 ID 无效：{e:#}"))?;
    AssetId::new(asset).map_err(|e| format!("--instance 的资产 ID 无效：{e:#}"))?;
    config.instances.push(InstanceArg {
        id: id.to_string(),
        asset: asset.to_string(),
    });
    Ok(())
}

fn push_parent(config: &mut CliConfig, text: &str) -> Result<(), String> {
    let (id, parent) = split_pair(text, "--parent")?;
    InstanceId::new(id).map_err(|e| format!("--parent 的实例 ID 无效：{e:#}"))?;
    let parent = if parent == "none" {
        None
    } else {
        InstanceId::new(parent).map_err(|e| format!("--parent 的父 ID 无效：{e:#}"))?;
        Some(parent.to_string())
    };
    config.parents.push(ParentArg {
        id: id.to_string(),
        parent,
    });
    Ok(())
}

fn take_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, String> {
    let Some(item) = args.get(*index) else {
        return Err(format!("{flag} 缺少取值"));
    };
    *index += 1;
    Ok(item.clone())
}

fn split_pair<'a>(value: &'a str, flag: &str) -> Result<(&'a str, &'a str), String> {
    let (key, rest) = value
        .split_once('=')
        .ok_or_else(|| format!("{flag} 需要 <ID>=<取值> 形式，收到 {value:?}"))?;
    let key = key.trim();
    let rest = rest.trim();
    if key.is_empty() || rest.is_empty() {
        return Err(format!("{flag} 的键与取值都不能为空：{value:?}"));
    }
    Ok((key, rest))
}

fn parse_set(config: &mut CliConfig, value: &str) -> Result<(), String> {
    let (id, numbers) = split_pair(value, "--set")?;
    InstanceId::new(id).map_err(|e| format!("--set 的实例 ID 无效：{e:#}"))?;
    let parts: Vec<&str> = numbers.split(',').map(str::trim).collect();
    if parts.len() != 7 {
        return Err(format!(
            "--set 需要 7 个数值 tx,ty,tz,yaw,sx,sy,sz，收到 {} 个",
            parts.len()
        ));
    }
    let mut values = [0.0f32; 7];
    for (slot, part) in parts.iter().enumerate() {
        values[slot] = part
            .parse()
            .map_err(|_| format!("--set 第 {} 个数值无法解析：{part:?}", slot + 1))?;
    }
    let transform = Transform::from_rotation_y(values[3])
        .with_translation(Vec3::new(values[0], values[1], values[2]))
        .with_scale(Vec3::new(values[4], values[5], values[6]));
    transform
        .validate()
        .map_err(|error| format!("--set 的变换无效：{error:#}"))?;
    config.sets.push(SetArg {
        id: id.to_string(),
        translation: [values[0], values[1], values[2]],
        yaw: values[3],
        scale: [values[4], values[5], values[6]],
    });
    Ok(())
}

fn parse_size(value: &str) -> Result<(f32, f32), String> {
    let lower = value.to_ascii_lowercase();
    let (w, h) = lower
        .split_once('x')
        .ok_or_else(|| format!("--size 需要 <宽>x<高> 形式，收到 {value:?}"))?;
    let w: u32 = w
        .parse()
        .map_err(|_| format!("--size 宽度无法解析：{w:?}"))?;
    let h: u32 = h
        .parse()
        .map_err(|_| format!("--size 高度无法解析：{h:?}"))?;
    if !(320..=3840).contains(&w) || !(240..=2160).contains(&h) {
        return Err(format!(
            "--size 超出范围（宽 320..=3840，高 240..=2160）：{w}x{h}"
        ));
    }
    Ok((w as f32, h as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn time_flag_parses_in_edit_mode_and_defaults_to_none() {
        let plain = parse_cli(&args(&["--open", "scene.json"])).unwrap();
        assert!(plain.time.is_none());

        let fixed = parse_cli(&args(&["--open", "scene.json", "--time", "06:30"])).unwrap();
        assert_eq!(
            fixed.time,
            Some(stage::environment::LocalTimeSample::parse("06:30").unwrap())
        );
        let zoned = parse_cli(&args(&["--time", "2026-12-31T23:00:00-05:00"])).unwrap();
        assert_eq!(
            zoned.time.unwrap().format(),
            "2026-12-31T23:00:00.000-05:00"
        );
    }

    #[test]
    fn time_flag_rejects_run_mode_duplicates_and_bad_values() {
        let run = parse_cli(&args(&["--mode", "run", "--time", "06:30"])).unwrap_err();
        assert!(run.contains("运行模式始终取宿主现实时间"), "{run}");
        let duplicate = parse_cli(&args(&["--time", "06:30", "--time", "12:00"])).unwrap_err();
        assert!(duplicate.contains("--time 重复"), "{duplicate}");
        for bad in ["", "noon", "24:00", "2026-02-30T12:00:00Z", "12:00+15:00"] {
            let error = parse_cli(&args(&["--time", bad])).unwrap_err();
            assert!(error.contains("--time"), "{bad:?} => {error}");
        }
    }

    #[test]
    fn viewport_bench_parses_defaults_and_override_values() {
        let defaults = parse_cli(&args(&[
            "--open",
            "scene.json",
            "--viewport-bench",
            "report.json",
        ]))
        .unwrap();
        let bench = defaults.viewport_bench.expect("viewport bench options");
        assert_eq!(bench.report, PathBuf::from("report.json"));
        assert_eq!(bench.warmup_ms, 3_000);
        assert_eq!(bench.sample_ms, 10_000);
        assert_eq!(bench.yaw_rate_dps, 60.0);
        assert_eq!(bench.pitch_rate_dps, 0.0);
        assert_eq!(bench.timer_wait_ms, 1);
        assert_eq!(bench.expect_viewport_px, None);

        let parsed = parse_cli(&args(&[
            "--open",
            "scene.json",
            "--viewport-bench",
            "report.json",
            "--bench-warmup-seconds",
            "0",
            "--bench-seconds",
            "1.5",
            "--bench-yaw-dps",
            "-30",
            "--bench-pitch-dps",
            "5",
            "--bench-timer-ms",
            "16",
            "--bench-expect-viewport",
            "950X820",
        ]))
        .unwrap();
        let bench = parsed.viewport_bench.expect("viewport bench options");
        assert_eq!(bench.warmup_ms, 0);
        assert_eq!(bench.sample_ms, 1_500);
        assert_eq!(bench.yaw_rate_dps, -30.0);
        assert_eq!(bench.pitch_rate_dps, 5.0);
        assert_eq!(bench.timer_wait_ms, 16);
        assert_eq!(bench.expect_viewport_px, Some((950, 820)));
    }

    #[test]
    fn viewport_bench_rejects_invalid_combinations_and_values() {
        let missing_open = parse_cli(&args(&["--viewport-bench", "report.json"])).unwrap_err();
        assert!(missing_open.contains("--open"), "{missing_open}");
        let with_script = parse_cli(&args(&[
            "--open",
            "scene.json",
            "--ui-script",
            "steps.txt",
            "--evidence-dir",
            "ev",
            "--viewport-bench",
            "report.json",
        ]))
        .unwrap_err();
        assert!(with_script.contains("--ui-script"), "{with_script}");
        let stray =
            parse_cli(&args(&["--open", "scene.json", "--bench-seconds", "5"])).unwrap_err();
        assert!(stray.contains("--viewport-bench"), "{stray}");
        let zero_rates = parse_cli(&args(&[
            "--open",
            "scene.json",
            "--viewport-bench",
            "report.json",
            "--bench-yaw-dps",
            "0",
            "--bench-pitch-dps",
            "0",
        ]))
        .unwrap_err();
        assert!(zero_rates.contains("不能同时为 0"), "{zero_rates}");
        for (flag, value) in [
            ("--bench-seconds", "0"),
            ("--bench-seconds", "-1"),
            ("--bench-seconds", "3601"),
            ("--bench-warmup-seconds", "-0.5"),
            ("--bench-yaw-dps", "721"),
            ("--bench-pitch-dps", "NaN"),
            ("--bench-timer-ms", "0"),
            ("--bench-timer-ms", "1001"),
            ("--bench-expect-viewport", "950"),
            ("--bench-expect-viewport", "0x820"),
        ] {
            let error = parse_cli(&args(&[
                "--open",
                "scene.json",
                "--viewport-bench",
                "report.json",
                flag,
                value,
            ]))
            .unwrap_err();
            assert!(error.contains(flag), "{flag} {value} => {error}");
        }
        let duplicate = parse_cli(&args(&[
            "--open",
            "scene.json",
            "--viewport-bench",
            "a.json",
            "--viewport-bench",
            "b.json",
        ]))
        .unwrap_err();
        assert!(duplicate.contains("重复"), "{duplicate}");
    }
}
