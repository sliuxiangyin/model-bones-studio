//! 机位脚本动词：创建/更新/删除/默认机位、切换与推进过渡、观察模式、画幅与断言。
//!
//! 直接映射命令的动词返回 ScriptStep::Command，自动支持行首 `!` 的预期拒绝；
//! 需要由当前实际视角捕获预设的 camera-save / camera-update 单独处理。

use anyhow::{Result, anyhow, bail, ensure};

use crate::camera::{CameraMode, OutputAspect};

use super::{
    command::Command,
    script::{ScriptStep, numbers, parse_bool},
};

pub(super) fn parse(head: &str, rest: &str) -> Result<ScriptStep> {
    let mut parts = rest.split_whitespace();
    match head {
        "camera-save" | "camera-update" => parse_save(head, rest),
        "camera-switch" => {
            let id = parts
                .next()
                .ok_or_else(|| anyhow!("camera-switch 缺少机位 ID"))?;
            let transition_secs = match parts.next() {
                Some(value) => Some(value.parse::<f32>()?),
                None => None,
            };
            ensure!(
                parts.next().is_none(),
                "camera-switch 只接受 <ID> [过渡秒数]"
            );
            Ok(ScriptStep::Command(Command::ViewSwitchCamera {
                id: id.to_string(),
                transition_secs,
            }))
        }
        "camera-path" => {
            let id = parts
                .next()
                .ok_or_else(|| anyhow!("camera-path 缺少机位 ID"))?;
            let transition_secs = match parts.next() {
                Some(value) => Some(value.parse::<f32>()?),
                None => None,
            };
            ensure!(parts.next().is_none(), "camera-path 只接受 <ID> [过渡秒数]");
            Ok(ScriptStep::Command(Command::ViewProbeCameraPath {
                id: id.to_string(),
                transition_secs,
            }))
        }
        "camera-tick" => {
            let value = rest.trim();
            ensure!(!value.is_empty(), "camera-tick 需要累计时间（秒）");
            Ok(ScriptStep::Command(Command::ViewAdvanceTransition {
                delta_secs: value.parse()?,
            }))
        }
        "camera-mode" => {
            let mode_text = parts
                .next()
                .ok_or_else(|| anyhow!("camera-mode 缺少观察模式"))?;
            let mode = CameraMode::parse_str(mode_text).ok_or_else(|| {
                anyhow!("未知观察模式 {mode_text:?}（可选 free/orbit/fixed/target）")
            })?;
            let target = parts.next().map(str::to_string);
            ensure!(
                parts.next().is_none(),
                "camera-mode 只接受 <模式> [目标对象 ID]"
            );
            Ok(ScriptStep::Command(Command::ViewSetObserveMode {
                mode,
                target_object: target,
            }))
        }
        "camera-aspect" => {
            let value = rest.trim();
            let aspect =
                if value == "window" || value == "none" {
                    None
                } else {
                    Some(OutputAspect::parse_str(value).ok_or_else(|| {
                        anyhow!("未知输出画幅 {value:?}（可选 16:9/9:16/window）")
                    })?)
                };
            Ok(ScriptStep::Command(Command::ViewSetOutputAspect { aspect }))
        }
        "camera-fly" => {
            let values = numbers::<3>(rest.trim())?;
            Ok(ScriptStep::Command(Command::ViewFly {
                forward: values[0],
                right: values[1],
                up: values[2],
            }))
        }
        "camera-look" => {
            let values = numbers::<2>(rest.trim())?;
            Ok(ScriptStep::Command(Command::ViewLook {
                yaw_degrees: values[0],
                pitch_degrees: values[1],
            }))
        }
        "camera-default" => {
            let value = rest.trim();
            ensure!(!value.is_empty(), "camera-default 需要 <ID> 或 none");
            let id = if matches!(value, "none" | "null" | "clear") {
                None
            } else {
                Some(value.to_string())
            };
            Ok(ScriptStep::Command(Command::SetDefaultCamera { id }))
        }
        "camera-remove" => {
            let id = rest.trim();
            ensure!(!id.is_empty(), "camera-remove 需要机位 ID");
            Ok(ScriptStep::Command(Command::RemoveCamera {
                id: id.to_string(),
            }))
        }
        "camera-matrix" => {
            ensure!(rest.trim().is_empty(), "camera-matrix 不接受参数");
            Ok(ScriptStep::CameraMatrix)
        }
        "assert-camera-count" => {
            ensure!(!rest.trim().is_empty(), "assert-camera-count 需要数量");
            Ok(ScriptStep::AssertCameraCount(rest.trim().parse()?))
        }
        "assert-active-camera" => Ok(ScriptStep::AssertActiveCamera(parse_optional_id(rest))),
        "assert-default-camera" => Ok(ScriptStep::AssertDefaultCamera(parse_optional_id(rest))),
        "assert-camera-target" => Ok(ScriptStep::AssertCameraTarget(parse_optional_id(rest))),
        "assert-observe-mode" => {
            let mode = CameraMode::parse_str(rest.trim()).ok_or_else(|| {
                anyhow!(
                    "未知观察模式 {:?}（可选 free/orbit/fixed/target）",
                    rest.trim()
                )
            })?;
            Ok(ScriptStep::AssertObserveMode(mode))
        }
        "assert-output-aspect" => {
            let value = rest.trim();
            let aspect =
                if value == "window" || value == "none" {
                    None
                } else {
                    Some(OutputAspect::parse_str(value).ok_or_else(|| {
                        anyhow!("未知输出画幅 {value:?}（可选 16:9/9:16/window）")
                    })?)
                };
            Ok(ScriptStep::AssertOutputAspect(aspect))
        }
        "assert-camera-warning" => {
            let flag = parse_bool(rest.trim())?;
            Ok(ScriptStep::AssertCameraWarning(flag))
        }
        "assert-camera" => parse_assert_camera(rest),
        other => bail!("未知机位指令 {other:?}"),
    }
}

fn parse_optional_id(rest: &str) -> Option<String> {
    let value = rest.trim();
    if value.is_empty() || matches!(value, "none" | "null") {
        None
    } else {
        Some(value.to_string())
    }
}

fn parse_save(head: &str, rest: &str) -> Result<ScriptStep> {
    let mut parts = rest.split_whitespace();
    let id = parts
        .next()
        .ok_or_else(|| anyhow!("{head} 缺少机位 ID"))?
        .to_string();
    ensure!(!id.trim().is_empty(), "{head} 的机位 ID 不能为空");
    let mut target = None;
    let mut transition_secs = 0.5f32;
    let mut fov = None;
    let mut near = None;
    let mut far = None;
    for token in parts {
        let (key, value) = token
            .split_once('=')
            .ok_or_else(|| anyhow!("{head} 参数需要 key=value 形式，收到 {token:?}"))?;
        match key {
            "target" => {
                ensure!(!value.trim().is_empty(), "target 取值不能为空");
                target = Some(value.trim().to_string());
            }
            "transition" => {
                transition_secs = value.trim().parse()?;
            }
            "fov" => {
                fov = Some(value.trim().parse()?);
            }
            "near" => {
                near = Some(value.trim().parse()?);
            }
            "far" => {
                far = Some(value.trim().parse()?);
            }
            other => bail!("未知 {head} 参数 {other:?}（可选 target/transition/fov/near/far）"),
        }
    }
    ensure!(
        near.is_some() == far.is_some(),
        "{head} 的 near 与 far 必须同时提供"
    );
    Ok(ScriptStep::CameraSave {
        id,
        target,
        transition_secs,
        fov,
        near,
        far,
        update: head == "camera-update",
        expect_reject: false,
    })
}

fn parse_assert_camera(rest: &str) -> Result<ScriptStep> {
    let parts: Vec<&str> = rest.split_whitespace().collect();
    ensure!(
        parts.len() == 3 || parts.len() == 4,
        "assert-camera 需要 <位置 x,y,z> <目标 x,y,z> <fov> [容差]"
    );
    let position = numbers::<3>(parts[0])?;
    let target = numbers::<3>(parts[1])?;
    let fov = parts[2].parse::<f32>()?;
    let tolerance = match parts.get(3) {
        Some(value) => value.parse::<f32>()?,
        None => 1e-4,
    };
    ensure!(
        tolerance.is_finite() && tolerance >= 0.0,
        "容差必须是非负有限值"
    );
    Ok(ScriptStep::AssertCamera {
        position,
        target,
        fov,
        tolerance,
    })
}
