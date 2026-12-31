//! 时间与自动昼夜脚本动词：固定/宿主时间注入、参数报告与断言。
//!
//! `fixed-time` 走命令入口（运行模式会被拒绝）；`host-time` 直接注入宿主采样样本，
//! 用于无头回归模拟跨日、时区变化、校时回拨与休眠恢复。所有时间规格支持
//! `YYYY-MM-DDTHH:MM[:SS[.mmm]][Z|±HH:MM]` 与省略日期的 `HH:MM[:SS[.mmm]][Z|±HH:MM]`。

use anyhow::{Result, anyhow, bail, ensure};

use crate::environment::LocalTimeSample;

use super::{
    command::Command,
    script::{ScriptStep, numbers, parse_bool},
};

/// 解析时间类指令；其他指令返回错误。
pub(super) fn parse(head: &str, rest: &str) -> Result<ScriptStep> {
    let value = rest.trim();
    match head {
        "fixed-time" => {
            if value == "live" {
                Ok(ScriptStep::Command(Command::ViewSetFixedTime {
                    time: None,
                }))
            } else {
                let sample = parse_sample(value, "fixed-time")?;
                Ok(ScriptStep::Command(Command::ViewSetFixedTime {
                    time: Some(sample),
                }))
            }
        }
        "host-time" => Ok(ScriptStep::HostTime(parse_sample(value, "host-time")?)),
        "daylight-report" => {
            if !value.is_empty() {
                bail!("daylight-report 不接受参数，收到 {value:?}");
            }
            Ok(ScriptStep::DaylightReport)
        }
        "assert-fixed-time" => {
            if matches!(value, "none" | "live") {
                Ok(ScriptStep::AssertFixedTime(None))
            } else {
                Ok(ScriptStep::AssertFixedTime(Some(parse_sample(
                    value,
                    "assert-fixed-time",
                )?)))
            }
        }
        "assert-host-time" => Ok(ScriptStep::AssertHostTime(parse_sample(
            value,
            "assert-host-time",
        )?)),
        "assert-effective-time" => {
            if value == "none" {
                Ok(ScriptStep::AssertEffectiveTime(None))
            } else {
                Ok(ScriptStep::AssertEffectiveTime(Some(parse_sample(
                    value,
                    "assert-effective-time",
                )?)))
            }
        }
        "assert-daylight-enabled" => Ok(ScriptStep::AssertDaylightEnabled(parse_bool(value)?)),
        "assert-daylight-intensity" | "assert-daylight-kelvin" => {
            let (expected, tolerance) = parse_expected_tolerance(head, value)?;
            Ok(if head == "assert-daylight-intensity" {
                ScriptStep::AssertDaylightIntensity {
                    expected,
                    tolerance,
                }
            } else {
                ScriptStep::AssertDaylightKelvin {
                    expected,
                    tolerance,
                }
            })
        }
        "assert-daylight-direction" => {
            let tokens: Vec<&str> = value.split_whitespace().collect();
            ensure!(
                tokens.len() == 2,
                "assert-daylight-direction 需要 <x,y,z> <容差>，收到 {} 项",
                tokens.len()
            );
            let expected = numbers::<3>(tokens[0])?;
            let tolerance = parse_tolerance(head, tokens[1])?;
            ensure!(
                expected.iter().all(|component| component.is_finite()),
                "方向期望值必须是有限数值"
            );
            Ok(ScriptStep::AssertDaylightDirection {
                expected,
                tolerance,
            })
        }
        other => bail!("未知时间指令 {other:?}"),
    }
}

fn parse_sample(value: &str, head: &str) -> Result<LocalTimeSample> {
    ensure!(
        !value.is_empty(),
        "{head} 需要时间（HH:MM 或 YYYY-MM-DDTHH:MM[:SS[.mmm]][Z|±HH:MM]）"
    );
    LocalTimeSample::parse(value).map_err(|error| anyhow!("{head} 时间规格无效：{error:#}"))
}

fn parse_expected_tolerance(head: &str, value: &str) -> Result<(f32, f32)> {
    let tokens: Vec<&str> = value.split_whitespace().collect();
    ensure!(
        tokens.len() == 2,
        "{head} 需要 <期望值> <容差>，收到 {} 项",
        tokens.len()
    );
    let expected: f32 = tokens[0]
        .parse()
        .ok()
        .filter(|number: &f32| number.is_finite())
        .ok_or_else(|| anyhow!("{head} 期望值必须是有限数值，收到 {:?}", tokens[0]))?;
    let tolerance = parse_tolerance(head, tokens[1])?;
    Ok((expected, tolerance))
}

fn parse_tolerance(head: &str, text: &str) -> Result<f32> {
    let tolerance: f32 = text
        .parse()
        .ok()
        .filter(|number: &f32| number.is_finite() && *number >= 0.0)
        .ok_or_else(|| anyhow!("{head} 容差必须是非负有限数值，收到 {text:?}"))?;
    Ok(tolerance)
}
