//! `--arp-rig` 命令行入口：解析 ARP 参数并在真实模型上跑通设置与骨架生成链路。

use std::path::PathBuf;

use anyhow::{bail, Context, Result};

use super::arp_rig::{
    detect_rig, detect_rig_detailed, format_report, ArpRigOptions, ArpRigSettings,
};
use super::arp_rig_dump;
use model_core::arp::smart_skeleton::{ShouldersAlign, SpineShape};

/// 跑一次全链路并打印报告；模型取 `--model` 或当前运行时默认模型。
pub fn run(args: &[String]) -> Result<()> {
    let (options, model, dump) = parse_args(args)?;
    let model_path = match model {
        Some(path) => path,
        None => crate::runtime::model_path()
            .context("未选择模型：用 --model <glb> 指定，或先选择模型")?,
    };
    let outcome = match &dump {
        Some(path) => {
            let detailed =
                detect_rig_detailed(&model_path, &options, |stage| println!("· {stage}"))?;
            arp_rig_dump::write_dump(path, &model_path, &options, &detailed)?;
            detailed.outcome
        }
        None => detect_rig(&model_path, &options, |stage| println!("· {stage}"))?,
    };
    println!("ARP 骨架生成完成 · 变形骨 {} 根", outcome.rig.len());
    print!("{}", format_report(&outcome));
    Ok(())
}

/// 解析 `--arp-rig` 之后的开关；未知的 `--` 选项直接报错。
pub(super) fn parse_args(
    args: &[String],
) -> Result<(ArpRigOptions, Option<PathBuf>, Option<PathBuf>)> {
    let mut options = ArpRigOptions::default();
    let mut model = None;
    let mut dump = None;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        index = if flag == "--arp-rig" {
            index + 1
        } else if flag == "--model" {
            let (value, next) = required_value(args, index, flag)?;
            model = Some(PathBuf::from(value));
            next
        } else if flag == "--dump" {
            let (value, next) = required_value(args, index, flag)?;
            dump = Some(PathBuf::from(value));
            next
        } else if is_bool_flag(flag) {
            let (value, next) = optional_bool(args, index, flag)?;
            apply_bool(&mut options, flag, value);
            next
        } else if is_value_flag(flag) {
            let (value, next) = required_value(args, index, flag)?;
            apply_value(&mut options, flag, value)?;
            next
        } else if flag.starts_with("--") {
            bail!("未知的 --arp-rig 选项：{flag}（支持 --smart-depth/--spine-count/--spine-shape/--shoulders-align/--neck-count/--twist-count/--root-vertical/--breast/--fingers/--fingers-to-detect/--hands/--model/--dump）");
        } else {
            index + 1
        };
    }
    validate(&options.settings)?;
    Ok((options, model, dump))
}

fn is_bool_flag(flag: &str) -> bool {
    matches!(flag, "--smart-depth" | "--root-vertical" | "--breast" | "--fingers" | "--hands")
}

fn is_value_flag(flag: &str) -> bool {
    matches!(
        flag,
        "--spine-count"
            | "--neck-count"
            | "--twist-count"
            | "--fingers-to-detect"
            | "--spine-shape"
            | "--shoulders-align"
    )
}

fn apply_bool(options: &mut ArpRigOptions, flag: &str, value: bool) {
    match flag {
        "--smart-depth" => options.settings.smart_depth = value,
        "--root-vertical" => options.settings.root_vertical = value,
        "--breast" => options.settings.breast = value,
        "--fingers" => options.settings.fingers_enable = value,
        "--hands" => options.detect_hands = value,
        _ => {}
    }
}

fn apply_value(options: &mut ArpRigOptions, flag: &str, value: &str) -> Result<()> {
    match flag {
        "--spine-count" => options.settings.spine_count = parse_usize(flag, value)?,
        "--neck-count" => options.settings.neck_count = parse_usize(flag, value)?,
        "--twist-count" => options.settings.twist_count = parse_usize(flag, value)?,
        "--fingers-to-detect" => {
            options.settings.fingers_to_detect = value
                .parse()
                .with_context(|| format!("{flag} 需要 0–5 的整数，收到 {value}"))?;
        }
        "--spine-shape" => options.settings.spine_shape = parse_spine_shape(value)?,
        "--shoulders-align" => options.settings.shoulders_align = parse_shoulders(value)?,
        _ => {}
    }
    Ok(())
}

fn required_value<'a>(args: &'a [String], index: usize, flag: &str) -> Result<(&'a str, usize)> {
    let value = args
        .get(index + 1)
        .filter(|value| !value.starts_with("--"))
        .with_context(|| format!("{flag} 需要一个参数值"))?;
    Ok((value.as_str(), index + 2))
}

fn optional_bool(args: &[String], index: usize, flag: &str) -> Result<(bool, usize)> {
    match args.get(index + 1).filter(|value| !value.starts_with("--")) {
        Some(text) => Ok((parse_bool(flag, text)?, index + 2)),
        None => Ok((true, index + 1)),
    }
}

fn parse_bool(flag: &str, text: &str) -> Result<bool> {
    match text.to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Ok(true),
        "off" | "false" | "0" | "no" => Ok(false),
        other => bail!("{flag} 只接受 on/off，收到 {other}"),
    }
}

fn parse_usize(flag: &str, text: &str) -> Result<usize> {
    text.parse()
        .with_context(|| format!("{flag} 需要整数，收到 {text}"))
}

fn parse_spine_shape(text: &str) -> Result<SpineShape> {
    match text.to_ascii_uppercase().replace('-', "_").as_str() {
        "STRAIGHT" => Ok(SpineShape::Straight),
        "MODEL_FIT" => Ok(SpineShape::ModelFit),
        "ARCHED" => Ok(SpineShape::Arched),
        other => bail!("--spine-shape 只接受 STRAIGHT/MODEL_FIT/ARCHED，收到 {other}"),
    }
}

fn parse_shoulders(text: &str) -> Result<ShouldersAlign> {
    match text.to_ascii_uppercase().replace('-', "_").as_str() {
        "STRAIGHT" => Ok(ShouldersAlign::Straight),
        "MODEL_FIT" => Ok(ShouldersAlign::ModelFit),
        "TILTED" => Ok(ShouldersAlign::Tilted),
        other => bail!("--shoulders-align 只接受 STRAIGHT/MODEL_FIT/TILTED，收到 {other}"),
    }
}

fn validate(settings: &ArpRigSettings) -> Result<()> {
    if !(3..=6).contains(&settings.spine_count) {
        bail!("--spine-count 首期只支持 3–6，收到 {}", settings.spine_count);
    }
    if !(1..=16).contains(&settings.neck_count) {
        bail!("--neck-count 只支持 1–16，收到 {}", settings.neck_count);
    }
    if !(1..=32).contains(&settings.twist_count) {
        bail!("--twist-count 只支持 1–32，收到 {}", settings.twist_count);
    }
    match settings.fingers_to_detect {
        0 | 4 | 5 => {}
        1..=3 => bail!(
            "--fingers-to-detect 首期只支持 0/4/5（1–3 在 ARP LEGACY 引擎会异常），收到 {}",
            settings.fingers_to_detect
        ),
        other => bail!("--fingers-to-detect 只支持 0/4/5，收到 {other}"),
    }
    Ok(())
}
