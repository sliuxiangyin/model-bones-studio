//! P8 性能探测与场景切换参数：`--bench` 与 `--switch-loop`。
//!
//! 解析阶段只做参数与格式校验，不访问文件系统；输出路径的实际预检在入口层完成。

use std::path::PathBuf;

use crate::environment::LocalTimeSample;

use super::{CliError, parse_output, parse_size};

/// 性能采样的相机运动方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchMode {
    /// 固定机位：始终使用场景打开后的当前相机。
    Fixed,
    /// 运镜：在场景内两个已保存机位之间按最短弧连续插值往返。
    Move,
}

impl BenchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Move => "move",
        }
    }
}

/// 一次性能采样所需的全部参数。
#[derive(Debug, Clone, PartialEq)]
pub struct BenchArgs {
    pub scene: PathBuf,
    pub report: PathBuf,
    pub raw: PathBuf,
    pub png: Option<PathBuf>,
    pub size: (u32, u32),
    pub mode: BenchMode,
    /// 预热时长（毫秒）；预热帧不计入统计。
    pub warmup_ms: u64,
    /// 采样时长（毫秒）。
    pub sample_ms: u64,
    pub snapshot_interval_ms: u64,
    pub sample_count: u32,
    pub time: Option<LocalTimeSample>,
    /// 运镜往返一个周期的时长（毫秒）。
    pub move_cycle_ms: u64,
    pub move_from: Option<String>,
    pub move_to: Option<String>,
}

/// 一次场景往返切换探测所需的全部参数。
#[derive(Debug, Clone, PartialEq)]
pub struct SwitchLoopArgs {
    pub scene_a: PathBuf,
    pub scene_b: PathBuf,
    pub rounds: u32,
    pub report: PathBuf,
    pub size: (u32, u32),
    pub shots_dir: Option<PathBuf>,
    pub corrupt: Vec<PathBuf>,
    pub time: Option<LocalTimeSample>,
    pub sample_count: u32,
}

/// 解析性能采样参数。
pub fn parse_bench(args: &[String]) -> Result<BenchArgs, CliError> {
    let mut headless = false;
    let mut scene: Option<PathBuf> = None;
    let mut report: Option<PathBuf> = None;
    let mut raw: Option<PathBuf> = None;
    let mut png: Option<PathBuf> = None;
    let mut size: Option<(u32, u32)> = None;
    let mut mode = BenchMode::Fixed;
    let mut mode_seen = false;
    let mut warmup_ms: Option<u64> = None;
    let mut sample_ms: Option<u64> = None;
    let mut snapshot_interval_ms: Option<u64> = None;
    let mut sample_count: Option<u32> = None;
    let mut time: Option<LocalTimeSample> = None;
    let mut move_cycle_ms: Option<u64> = None;
    let mut move_from: Option<String> = None;
    let mut move_to: Option<String> = None;
    let mut args = args.iter().map(String::as_str);

    while let Some(arg) = args.next() {
        match arg {
            "--headless" => headless = true,
            "--bench" => {
                if scene.is_some() {
                    return Err(CliError("--bench 重复".into()));
                }
                scene = Some(parse_input(&mut args, "--bench")?);
            }
            "--report" => {
                if report.is_some() {
                    return Err(CliError("--report 重复".into()));
                }
                report = parse_once_output(&mut args, "--report")?;
            }
            "--raw" => {
                if raw.is_some() {
                    return Err(CliError("--raw 重复".into()));
                }
                raw = parse_once_output(&mut args, "--raw")?;
            }
            "--png" => {
                if png.is_some() {
                    return Err(CliError("--png 重复".into()));
                }
                png = parse_once_output(&mut args, "--png")?;
            }
            "--size" => {
                if size.is_some() {
                    return Err(CliError("--size 重复".into()));
                }
                size = parse_once_size(&mut args)?;
            }
            "--mode" => {
                if mode_seen {
                    return Err(CliError("--mode 重复".into()));
                }
                let value = next_value(&mut args, "--mode")?;
                mode = match value {
                    "fixed" => BenchMode::Fixed,
                    "move" => BenchMode::Move,
                    other => {
                        return Err(CliError(format!(
                            "--mode 只接受 fixed 或 move，收到 {other}"
                        )));
                    }
                };
                mode_seen = true;
            }
            "--warmup-seconds" => {
                if warmup_ms.is_some() {
                    return Err(CliError("--warmup-seconds 重复".into()));
                }
                let value = next_value(&mut args, "--warmup-seconds")?;
                warmup_ms = Some(parse_seconds(&value, "--warmup-seconds", true)?);
            }
            "--sample-seconds" => {
                if sample_ms.is_some() {
                    return Err(CliError("--sample-seconds 重复".into()));
                }
                let value = next_value(&mut args, "--sample-seconds")?;
                sample_ms = Some(parse_seconds(&value, "--sample-seconds", false)?);
            }
            "--snapshot-interval-ms" => {
                if snapshot_interval_ms.is_some() {
                    return Err(CliError("--snapshot-interval-ms 重复".into()));
                }
                let value = next_value(&mut args, "--snapshot-interval-ms")?;
                let parsed = value
                    .parse::<u64>()
                    .ok()
                    .filter(|ms| *ms > 0)
                    .ok_or_else(|| {
                        CliError(format!(
                            "--snapshot-interval-ms 必须是大于 0 的整数，收到 {value}"
                        ))
                    })?;
                snapshot_interval_ms = Some(parsed);
            }
            "--msaa" => {
                if sample_count.is_some() {
                    return Err(CliError("--msaa 重复".into()));
                }
                let value = next_value(&mut args, "--msaa")?;
                sample_count = Some(parse_msaa(&value)?);
            }
            "--time" => {
                if time.is_some() {
                    return Err(CliError("--time 重复".into()));
                }
                let value = next_value(&mut args, "--time")?;
                time = Some(parse_time(&value)?);
            }
            "--move-cycle-seconds" => {
                if move_cycle_ms.is_some() {
                    return Err(CliError("--move-cycle-seconds 重复".into()));
                }
                let value = next_value(&mut args, "--move-cycle-seconds")?;
                move_cycle_ms = Some(parse_seconds(&value, "--move-cycle-seconds", false)?);
            }
            "--move-from" => {
                move_from = Some(parse_once_id(&mut args, "--move-from", move_from.is_some())?);
            }
            "--move-to" => {
                move_to = Some(parse_once_id(&mut args, "--move-to", move_to.is_some())?);
            }
            other => return Err(CliError(format!("未知参数 {other}"))),
        }
    }

    if !headless {
        return Err(CliError("缺少 --headless：性能采样只有无头模式".into()));
    }
    if let (Some(from), Some(to)) = (&move_from, &move_to)
        && from == to
    {
        return Err(CliError("--move-from 与 --move-to 不能是同一个机位".into()));
    }
    Ok(BenchArgs {
        scene: scene.ok_or_else(|| CliError("缺少 --bench".into()))?,
        report: report.ok_or_else(|| CliError("缺少 --report".into()))?,
        raw: raw.ok_or_else(|| CliError("缺少 --raw".into()))?,
        png,
        size: size.unwrap_or((1280, 720)),
        mode,
        warmup_ms: warmup_ms.unwrap_or(10_000),
        sample_ms: sample_ms.unwrap_or(60_000),
        snapshot_interval_ms: snapshot_interval_ms.unwrap_or(1_000),
        sample_count: sample_count.unwrap_or(1),
        time,
        move_cycle_ms: move_cycle_ms.unwrap_or(12_000),
        move_from,
        move_to,
    })
}

/// 解析场景往返切换参数。
pub fn parse_switch_loop(args: &[String]) -> Result<SwitchLoopArgs, CliError> {
    let mut headless = false;
    let mut scene_a: Option<PathBuf> = None;
    let mut scene_b: Option<PathBuf> = None;
    let mut rounds: Option<u32> = None;
    let mut report: Option<PathBuf> = None;
    let mut size: Option<(u32, u32)> = None;
    let mut shots_dir: Option<PathBuf> = None;
    let mut corrupt: Vec<PathBuf> = Vec::new();
    let mut time: Option<LocalTimeSample> = None;
    let mut sample_count: Option<u32> = None;
    let mut args = args.iter().map(String::as_str);

    while let Some(arg) = args.next() {
        match arg {
            "--headless" => headless = true,
            "--switch-loop" => {
                if scene_a.is_some() {
                    return Err(CliError("--switch-loop 重复".into()));
                }
                scene_a = Some(parse_input(&mut args, "--switch-loop")?);
            }
            "--scene-b" => {
                if scene_b.is_some() {
                    return Err(CliError("--scene-b 重复".into()));
                }
                scene_b = Some(parse_input(&mut args, "--scene-b")?);
            }
            "--rounds" => {
                if rounds.is_some() {
                    return Err(CliError("--rounds 重复".into()));
                }
                let value = next_value(&mut args, "--rounds")?;
                let parsed = value
                    .parse::<u32>()
                    .ok()
                    .filter(|rounds| (1..=1000).contains(rounds))
                    .ok_or_else(|| {
                        CliError(format!("--rounds 必须是 1..=1000 的整数，收到 {value}"))
                    })?;
                rounds = Some(parsed);
            }
            "--report" => {
                if report.is_some() {
                    return Err(CliError("--report 重复".into()));
                }
                report = parse_once_output(&mut args, "--report")?;
            }
            "--size" => {
                if size.is_some() {
                    return Err(CliError("--size 重复".into()));
                }
                size = parse_once_size(&mut args)?;
            }
            "--shots-dir" => {
                if shots_dir.is_some() {
                    return Err(CliError("--shots-dir 重复".into()));
                }
                let value = next_value(&mut args, "--shots-dir")?;
                if value.trim().is_empty() {
                    return Err(CliError("--shots-dir 不能为空".into()));
                }
                shots_dir = Some(PathBuf::from(value));
            }
            "--corrupt" => {
                let value = next_value(&mut args, "--corrupt")?;
                if value.trim().is_empty() {
                    return Err(CliError("--corrupt 不能为空".into()));
                }
                corrupt.push(PathBuf::from(value));
            }
            "--time" => {
                if time.is_some() {
                    return Err(CliError("--time 重复".into()));
                }
                let value = next_value(&mut args, "--time")?;
                time = Some(parse_time(&value)?);
            }
            "--msaa" => {
                if sample_count.is_some() {
                    return Err(CliError("--msaa 重复".into()));
                }
                let value = next_value(&mut args, "--msaa")?;
                sample_count = Some(parse_msaa(&value)?);
            }
            other => return Err(CliError(format!("未知参数 {other}"))),
        }
    }

    if !headless {
        return Err(CliError(
            "缺少 --headless：场景切换探测只有无头模式".into(),
        ));
    }
    Ok(SwitchLoopArgs {
        scene_a: scene_a.ok_or_else(|| CliError("缺少 --switch-loop".into()))?,
        scene_b: scene_b.ok_or_else(|| CliError("缺少 --scene-b".into()))?,
        rounds: rounds.unwrap_or(5),
        report: report.ok_or_else(|| CliError("缺少 --report".into()))?,
        size: size.unwrap_or((1280, 720)),
        shots_dir,
        corrupt,
        time,
        sample_count: sample_count.unwrap_or(1),
    })
}

fn next_value<'a>(
    args: &mut impl Iterator<Item = &'a str>,
    name: &str,
) -> Result<&'a str, CliError> {
    args.next()
        .ok_or_else(|| CliError(format!("{name} 缺少取值")))
}

fn parse_input<'a>(
    args: &mut impl Iterator<Item = &'a str>,
    name: &str,
) -> Result<PathBuf, CliError> {
    let value = next_value(args, name)?;
    if value.trim().is_empty() {
        return Err(CliError(format!("{name} 不能为空")));
    }
    Ok(PathBuf::from(value))
}

fn parse_once_output<'a>(
    args: &mut impl Iterator<Item = &'a str>,
    name: &str,
) -> Result<Option<PathBuf>, CliError> {
    let value = next_value(args, name)?;
    parse_output(value).map(Some)
}

fn parse_once_size<'a>(
    args: &mut impl Iterator<Item = &'a str>,
) -> Result<Option<(u32, u32)>, CliError> {
    let value = next_value(args, "--size")?;
    parse_size(value).map(Some)
}

fn parse_once_id<'a>(
    args: &mut impl Iterator<Item = &'a str>,
    name: &str,
    already: bool,
) -> Result<String, CliError> {
    if already {
        return Err(CliError(format!("{name} 重复")));
    }
    let value = next_value(args, name)?;
    if value.trim().is_empty() || value.chars().any(char::is_whitespace) {
        return Err(CliError(format!("{name} 不能为空或含空白")));
    }
    Ok(value.to_string())
}

fn parse_msaa(value: &str) -> Result<u32, CliError> {
    value
        .parse::<u32>()
        .ok()
        .filter(|samples| *samples == 1 || *samples == 4)
        .ok_or_else(|| CliError(format!("--msaa 只接受 1 或 4，收到 {value}")))
}

fn parse_time(value: &str) -> Result<LocalTimeSample, CliError> {
    LocalTimeSample::parse(value)
        .map_err(|error| CliError(format!("--time 时间规格无效：{error:#}")))
}

/// 把秒数换成毫秒；允许 0 秒时结果可为 0，否则至少 1 毫秒。
fn parse_seconds(value: &str, name: &str, allow_zero: bool) -> Result<u64, CliError> {
    let seconds: f64 = value
        .parse()
        .ok()
        .filter(|seconds: &f64| seconds.is_finite())
        .ok_or_else(|| CliError(format!("{name} 需要有限数值，收到 {value}")))?;
    if seconds < 0.0 || (!allow_zero && seconds <= 0.0) || seconds > 3600.0 {
        let range = if allow_zero {
            "0..=3600"
        } else {
            "(0, 3600]"
        };
        return Err(CliError(format!(
            "{name} 秒数必须在 {range} 之间，收到 {value}"
        )));
    }
    let millis = (seconds * 1000.0).round() as u64;
    if !allow_zero && millis == 0 {
        return Err(CliError(format!(
            "{name} 秒数换算后不足 1 毫秒，收到 {value}"
        )));
    }
    Ok(millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_bench_ok(args: &[&str]) -> BenchArgs {
        let owned: Vec<String> = args.iter().map(|value| value.to_string()).collect();
        parse_bench(&owned).expect("应通过")
    }

    fn parse_switch_ok(args: &[&str]) -> SwitchLoopArgs {
        let owned: Vec<String> = args.iter().map(|value| value.to_string()).collect();
        parse_switch_loop(&owned).expect("应通过")
    }

    #[test]
    fn bench_defaults_and_explicit_values() {
        let base = [
            "--headless",
            "--bench",
            "scene.json",
            "--report",
            "out/report.json",
            "--raw",
            "out/frames.jsonl",
        ];
        let parsed = parse_bench_ok(&base);
        assert_eq!(parsed.size, (1280, 720));
        assert_eq!(parsed.mode, BenchMode::Fixed);
        assert_eq!(parsed.warmup_ms, 10_000);
        assert_eq!(parsed.sample_ms, 60_000);
        assert_eq!(parsed.snapshot_interval_ms, 1_000);
        assert_eq!(parsed.sample_count, 1);
        assert_eq!(parsed.move_cycle_ms, 12_000);

        let mut with_values = base.to_vec();
        with_values.extend_from_slice(&[
            "--size",
            "640x360",
            "--mode",
            "move",
            "--warmup-seconds",
            "0.5",
            "--sample-seconds",
            "2",
            "--snapshot-interval-ms",
            "250",
            "--msaa",
            "4",
            "--time",
            "12:00",
            "--move-cycle-seconds",
            "4",
            "--move-from",
            "a",
            "--move-to",
            "b",
            "--png",
            "out/last.png",
        ]);
        let parsed = parse_bench_ok(&with_values);
        assert_eq!(parsed.size, (640, 360));
        assert_eq!(parsed.mode, BenchMode::Move);
        assert_eq!(parsed.warmup_ms, 500);
        assert_eq!(parsed.sample_ms, 2_000);
        assert_eq!(parsed.snapshot_interval_ms, 250);
        assert_eq!(parsed.sample_count, 4);
        assert_eq!(parsed.time, Some(LocalTimeSample::parse("12:00").unwrap()));
        assert_eq!(parsed.move_cycle_ms, 4_000);
        assert_eq!(parsed.move_from.as_deref(), Some("a"));
        assert_eq!(parsed.move_to.as_deref(), Some("b"));
        assert_eq!(parsed.png, Some(PathBuf::from("out/last.png")));
    }

    #[test]
    fn bench_rejects_bad_arguments() {
        let check = |args: &[&str]| {
            let owned: Vec<String> = args.iter().map(|value| value.to_string()).collect();
            parse_bench(&owned).expect_err("应报参数错误").0
        };
        assert!(check(&["--bench", "s.json", "--report", "r", "--raw", "raw"]).contains("headless"));
        assert!(check(&["--headless", "--report", "r", "--raw", "raw"]).contains("--bench"));
        assert!(check(&["--headless", "--bench", "s.json", "--raw", "raw"]).contains("--report"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r"]).contains("--raw"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--mode", "orbit"]).contains("fixed 或 move"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--mode", "fixed", "--mode", "move"]).contains("重复"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--sample-seconds", "0"]).contains("--sample-seconds"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--warmup-seconds", "-1"]).contains("--warmup-seconds"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--snapshot-interval-ms", "0"]).contains("--snapshot-interval-ms"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--msaa", "2"]).contains("--msaa"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--time", "25:00"]).contains("--time"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--move-from", "a", "--move-to", "a"]).contains("不能是同一个机位"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "r", "--raw", "raw", "--unknown"]).contains("未知参数"));
        assert!(check(&["--headless", "--bench", "s.json", "--report", "out/", "--raw", "raw"]).contains("文件名"));
    }

    #[test]
    fn switch_loop_parses_and_rejects_bad_arguments() {
        let parsed = parse_switch_ok(&[
            "--headless",
            "--switch-loop",
            "a.json",
            "--scene-b",
            "b.json",
            "--report",
            "out/report.json",
            "--rounds",
            "3",
            "--size",
            "320x180",
            "--shots-dir",
            "out/shots",
            "--corrupt",
            "bad1.json",
            "--corrupt",
            "bad2.json",
            "--time",
            "12:00",
        ]);
        assert_eq!(parsed.rounds, 3);
        assert_eq!(parsed.size, (320, 180));
        assert_eq!(parsed.corrupt.len(), 2);
        assert_eq!(parsed.shots_dir, Some(PathBuf::from("out/shots")));
        assert_eq!(parsed.time, Some(LocalTimeSample::parse("12:00").unwrap()));

        let defaults = parse_switch_ok(&[
            "--headless",
            "--switch-loop",
            "a.json",
            "--scene-b",
            "b.json",
            "--report",
            "r.json",
        ]);
        assert_eq!(defaults.rounds, 5);
        assert_eq!(defaults.sample_count, 1);

        let check = |args: &[&str]| {
            let owned: Vec<String> = args.iter().map(|value| value.to_string()).collect();
            parse_switch_loop(&owned).expect_err("应报参数错误").0
        };
        assert!(check(&["--switch-loop", "a", "--scene-b", "b", "--report", "r"]).contains("headless"));
        assert!(check(&["--headless", "--scene-b", "b", "--report", "r"]).contains("--switch-loop"));
        assert!(check(&["--headless", "--switch-loop", "a", "--report", "r"]).contains("--scene-b"));
        assert!(check(&["--headless", "--switch-loop", "a", "--scene-b", "b"]).contains("--report"));
        assert!(check(&["--headless", "--switch-loop", "a", "--scene-b", "b", "--report", "r", "--rounds", "0"]).contains("--rounds"));
        assert!(check(&["--headless", "--switch-loop", "a", "--scene-b", "b", "--report", "r", "--shots-dir", " "]).contains("--shots-dir"));
        assert!(check(&["--headless", "--switch-loop", "a", "--scene-b", "b", "--report", "r", "--corrupt", ""]).contains("--corrupt"));
        assert!(check(&["--headless", "--switch-loop", "a", "--scene-b", "b", "--report", "r", "--msaa", "3"]).contains("--msaa"));
    }

}
