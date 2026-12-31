//! 编辑脚本：把文本行解析成会话命令与断言，供无头验收与界面步进共用。
//!
//! 语法按行解析，`#` 开头是注释，空行忽略。行首加 `!` 表示这条命令必须被拒绝
//! （用于验证运行模式权限与锁定保护），命令成功反而算失败。

use anyhow::{Result, bail, ensure};
use glam::Vec3;

use crate::{
    camera::{CameraMode, OutputAspect},
    environment::LocalTimeSample,
    scene::{AssetId, InstanceId, Transform},
    spatial::ClearanceKind,
};

use super::{
    command::Command,
    permission::Mode,
    session::CameraRouteStatus,
    transform_tool::{TransformDelta, TransformKind, TransformSpace},
};

/// 一条脚本步骤。
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptStep {
    /// 导入资产：路径由执行器解码后转成 `Command::ImportAsset`。
    ImportAsset {
        id: AssetId,
        path: std::path::PathBuf,
    },
    /// 导入资产必须被拒绝（运行模式权限）。
    ExpectRejectImport {
        id: AssetId,
        path: std::path::PathBuf,
    },
    /// 打开场景文件（宿主实现读写）。
    OpenScene {
        path: std::path::PathBuf,
    },
    /// 打开场景必须被拒绝。
    ExpectRejectOpen {
        path: std::path::PathBuf,
    },
    /// 保存场景文件；路径为空表示保存到当前文档路径。
    SaveScene {
        path: Option<std::path::PathBuf>,
    },
    /// 保存必须被拒绝（运行模式权限或无效文档）。
    ExpectRejectSave {
        path: Option<std::path::PathBuf>,
    },
    /// 重新关联资产到新路径。
    RelinkAsset {
        id: AssetId,
        path: std::path::PathBuf,
    },
    /// 重新关联必须被拒绝。
    ExpectRejectRelink {
        id: AssetId,
        path: std::path::PathBuf,
    },
    /// 执行一条命令。
    Command(Command),
    /// 命令必须被拒绝。
    ExpectReject(Command),
    /// 切换会话模式。
    SetMode(Mode),
    /// 在视口本地像素坐标拾取并同步选择。
    Pick {
        x: f32,
        y: f32,
    },
    AssertHistory {
        undo: usize,
        redo: usize,
    },
    /// 断言选择；空表示没有选中对象。
    AssertSelection(Vec<String>),
    AssertCount(usize),
    /// 断言对象创建/文档顺序（按实例 ID 逐项精确比较）。
    AssertOrder(Vec<String>),
    /// 断言资产是否处于缺失占位状态。
    AssertAssetMissing {
        id: String,
        missing: bool,
    },
    /// 断言资产在工程中的相对路径。
    AssertAssetPath {
        id: String,
        path: String,
    },
    /// 断言实例世界原点的位置。
    AssertTranslation {
        id: String,
        position: [f32; 3],
    },
    /// 断言实例的局部变换：平移、绕 XYZ 欧拉角（度）与缩放。
    AssertTransform {
        id: String,
        translation: [f32; 3],
        rotation_degrees: [f32; 3],
        scale: [f32; 3],
    },
    AssertVisible {
        id: String,
        visible: bool,
    },
    AssertLocked {
        id: String,
        locked: bool,
    },
    /// 保存一份完整快照基线（实例、世界矩阵、包围盒与资产引用计数）。
    CaptureBaseline(String),
    /// 断言当前完整快照与命名基线逐项相等。
    AssertBaseline(String),
    /// 从当前实际视角创建/更新机位；expect_reject 对应行首 ! 权限负例。
    CameraSave {
        id: String,
        target: Option<String>,
        transition_secs: f32,
        fov: Option<f32>,
        near: Option<f32>,
        far: Option<f32>,
        update: bool,
        expect_reject: bool,
    },
    /// 打印当前视图/投影矩阵与相机数值。
    CameraMatrix,
    AssertCameraCount(usize),
    AssertActiveCamera(Option<String>),
    AssertDefaultCamera(Option<String>),
    AssertCameraTarget(Option<String>),
    AssertObserveMode(CameraMode),
    AssertOutputAspect(Option<OutputAspect>),
    AssertCameraWarning(bool),
    AssertCamera {
        position: [f32; 3],
        target: [f32; 3],
        fov: f32,
        tolerance: f32,
    },
    /// 断言最近一次贴合结果是否有支撑。
    AssertSnapSupported(bool),
    /// 断言最近一次贴合命中的支撑实例；None 表示无支撑。
    AssertSnapSurface(Option<String>),
    /// 断言最近一次贴合后的有符号距离。
    AssertSnapGap {
        expected: f32,
        tolerance: f32,
    },
    /// 断言最近一次机位路径查询/切换状态。
    AssertCameraRoute(CameraRouteStatus),
    /// 断言最近一次机位路径的阻挡见证实例；None 表示无见证。
    AssertCameraRouteWitness(Option<String>),
    /// 断言最近一次机位路径的判定类型（真实相交/保守或净空无见证）。
    AssertCameraRouteKind(Option<ClearanceKind>),
    /// 直接注入宿主时间样本（模拟宿主采样，用于跨日/时区/回拨/休眠回归）。
    HostTime(LocalTimeSample),
    /// 打印当前自动昼夜求值、时间来源与参数；未启用时说明手动光照。
    DaylightReport,
    /// 断言开发固定时刻；None 表示期望未固定。
    AssertFixedTime(Option<LocalTimeSample>),
    /// 断言最近一次宿主时间样本。
    AssertHostTime(LocalTimeSample),
    /// 断言当前有效时间（预留 None 表示期望未采样）。
    AssertEffectiveTime(Option<LocalTimeSample>),
    /// 断言自动昼夜独立开关。
    AssertDaylightEnabled(bool),
    /// 断言自动昼夜合成强度。
    AssertDaylightIntensity {
        expected: f32,
        tolerance: f32,
    },
    /// 断言自动昼夜色温。
    AssertDaylightKelvin {
        expected: f32,
        tolerance: f32,
    },
    /// 断言自动昼夜合成光方向。
    AssertDaylightDirection {
        expected: [f32; 3],
        tolerance: f32,
    },
    /// 打印当前状态摘要。
    Snapshot,
    Note(String),
}

/// 带行号与原文的步骤，报告里按行回显。
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptLine {
    pub line: usize,
    pub source: String,
    pub step: ScriptStep,
}

/// 解析整份脚本。
pub fn parse_script(text: &str) -> Result<Vec<ScriptLine>> {
    let mut out = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let (reject, body) = match trimmed.strip_prefix('!') {
            Some(rest) => (true, rest.trim()),
            None => (false, trimmed),
        };
        let step = parse_step(body)
            .map_err(|error| anyhow::anyhow!("第 {line} 行「{trimmed}」无法解析：{error}"))?;
        let step = match (reject, step) {
            (true, ScriptStep::Command(command)) => ScriptStep::ExpectReject(command),
            (true, ScriptStep::ImportAsset { id, path }) => {
                ScriptStep::ExpectRejectImport { id, path }
            }
            (true, ScriptStep::OpenScene { path }) => ScriptStep::ExpectRejectOpen { path },
            (true, ScriptStep::SaveScene { path }) => ScriptStep::ExpectRejectSave { path },
            (true, ScriptStep::RelinkAsset { id, path }) => {
                ScriptStep::ExpectRejectRelink { id, path }
            }
            (
                true,
                ScriptStep::CameraSave {
                    id,
                    target,
                    transition_secs,
                    fov,
                    near,
                    far,
                    update,
                    ..
                },
            ) => ScriptStep::CameraSave {
                id,
                target,
                transition_secs,
                fov,
                near,
                far,
                update,
                expect_reject: true,
            },
            (true, _) => {
                bail!("第 {line} 行：只有命令、资产导入、open/save/relink 可以标记为必须拒绝")
            }
            (false, other) => other,
        };
        out.push(ScriptLine {
            line,
            source: trimmed.to_string(),
            step,
        });
    }
    Ok(out)
}

/// 按指令族分发：结构、变换、观察、断言；未知指令在这里报错。
fn parse_step(body: &str) -> Result<ScriptStep> {
    let (head, rest) = split_head(body);
    match head {
        "asset" | "instance" | "create-group" | "parent" | "rename" | "replace" | "duplicate"
        | "delete" | "group" | "undo" | "redo" | "snap" => parse_structure(head, rest),
        "open" | "save" | "relink" => parse_file(head, rest),
        "set" | "set-q" | "begin" | "preview" | "commit" | "cancel" => parse_transform(head, rest),
        "visible" | "lock" | "select" | "clear" | "camera" | "orbit" | "frame" | "mode"
        | "pick" => parse_view(head, rest),
        "light-add" | "light-set" | "light-remove" | "env-set" => {
            super::script_lighting::parse(head, rest)
        }
        "fixed-time"
        | "host-time"
        | "daylight-report"
        | "assert-fixed-time"
        | "assert-host-time"
        | "assert-effective-time"
        | "assert-daylight-enabled"
        | "assert-daylight-intensity"
        | "assert-daylight-kelvin"
        | "assert-daylight-direction" => super::script_time::parse(head, rest),
        "camera-save"
        | "camera-update"
        | "camera-switch"
        | "camera-tick"
        | "camera-mode"
        | "camera-aspect"
        | "camera-fly"
        | "camera-look"
        | "camera-path"
        | "camera-default"
        | "camera-remove"
        | "camera-matrix"
        | "assert-camera-count"
        | "assert-active-camera"
        | "assert-default-camera"
        | "assert-camera-target"
        | "assert-observe-mode"
        | "assert-output-aspect"
        | "assert-camera-warning"
        | "assert-camera" => super::script_camera::parse(head, rest),
        "assert-history"
        | "assert-selection"
        | "assert-count"
        | "assert-order"
        | "assert-asset-missing"
        | "assert-asset-path"
        | "assert-translation"
        | "assert-transform"
        | "assert-visible"
        | "assert-locked"
        | "baseline"
        | "assert-baseline"
        | "assert-snap-supported"
        | "assert-snap-surface"
        | "assert-snap-gap"
        | "assert-camera-route"
        | "assert-camera-route-witness"
        | "assert-camera-route-kind"
        | "snapshot"
        | "note" => parse_assert(head, rest),
        other => bail!("未知指令 {other:?}"),
    }
}

/// 结构命令：资产、实例、父节点、名称、替换、复制、删除、分组与历史。
fn parse_structure(head: &str, rest: &str) -> Result<ScriptStep> {
    let mut parts = rest.split_whitespace();
    match head {
        "asset" => {
            let (id, path) = pair(rest)?;
            Ok(ScriptStep::ImportAsset {
                id: AssetId::new(id)?,
                path: path.into(),
            })
        }
        "instance" => {
            let (id, asset) = pair(rest)?;
            Ok(ScriptStep::Command(Command::CreateInstance {
                id: InstanceId::new(id)?,
                name: id.to_string(),
                asset: AssetId::new(asset)?,
                parent: None,
                transform: Transform::IDENTITY,
            }))
        }
        "create-group" => {
            let (id, name) = pair(rest)?;
            Ok(ScriptStep::Command(Command::CreateGroup {
                id: InstanceId::new(id)?,
                name: name.to_string(),
                parent: None,
                transform: Transform::IDENTITY,
            }))
        }
        "parent" => {
            let (id, parent) = pair(rest)?;
            let parent = if parent == "none" {
                None
            } else {
                Some(InstanceId::new(parent)?)
            };
            Ok(ScriptStep::Command(Command::SetParent {
                id: InstanceId::new(id)?,
                parent,
            }))
        }
        "rename" => {
            let (id, name) = pair(rest)?;
            Ok(ScriptStep::Command(Command::SetName {
                id: InstanceId::new(id)?,
                name: name.to_string(),
            }))
        }
        "replace" => {
            let (id, asset) = pair(rest)?;
            Ok(ScriptStep::Command(Command::ReplaceAsset {
                id: InstanceId::new(id)?,
                asset: AssetId::new(asset)?,
            }))
        }
        "snap" => {
            let id = rest.trim();
            ensure!(!id.is_empty(), "snap 需要实例 ID");
            Ok(ScriptStep::Command(Command::SnapToSupport {
                id: InstanceId::new(id)?,
            }))
        }
        "duplicate" => {
            let source = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少源实例 ID"))?;
            let id = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少新实例 ID"))?;
            Ok(ScriptStep::Command(Command::Duplicate {
                source: InstanceId::new(source)?,
                id: InstanceId::new(id)?,
            }))
        }
        "delete" => {
            let id = rest.trim();
            ensure!(!id.is_empty(), "缺少实例 ID");
            Ok(ScriptStep::Command(Command::Delete {
                id: InstanceId::new(id)?,
            }))
        }
        "group" => {
            let (id, rest) = pair(rest)?;
            let (name, members) = rest
                .split_once(char::is_whitespace)
                .ok_or_else(|| anyhow::anyhow!("分组需要名称与成员"))?;
            let members = members
                .split_whitespace()
                .map(InstanceId::new)
                .collect::<Result<Vec<_>>>()?;
            Ok(ScriptStep::Command(Command::Group {
                id: InstanceId::new(id)?,
                name: name.to_string(),
                members,
            }))
        }
        "undo" => Ok(ScriptStep::Command(Command::Undo)),
        "redo" => Ok(ScriptStep::Command(Command::Redo)),
        other => bail!("未知指令 {other:?}"),
    }
}

/// 场景文件命令：打开、保存与重新关联；路径原样保留（由宿主解析）。
fn parse_file(head: &str, rest: &str) -> Result<ScriptStep> {
    match head {
        "open" => {
            let path = rest.trim();
            ensure!(!path.is_empty(), "open 需要场景文件路径");
            Ok(ScriptStep::OpenScene {
                path: std::path::PathBuf::from(path),
            })
        }
        "save" => {
            let path = rest.trim();
            let path = if path.is_empty() {
                None
            } else {
                Some(std::path::PathBuf::from(path))
            };
            Ok(ScriptStep::SaveScene { path })
        }
        "relink" => {
            let (id, path) = pair(rest)?;
            Ok(ScriptStep::RelinkAsset {
                id: AssetId::new(id)?,
                path: std::path::PathBuf::from(path),
            })
        }
        other => bail!("未知指令 {other:?}"),
    }
}

/// 变换命令：数值设置、三轴事务的开始、预览、确认与取消。
fn parse_transform(head: &str, rest: &str) -> Result<ScriptStep> {
    let mut parts = rest.split_whitespace();
    match head {
        "set" => {
            let (id, values) = pair(rest)?;
            let values = numbers::<7>(values)?;
            Ok(ScriptStep::Command(Command::SetTransform {
                id: InstanceId::new(id)?,
                transform: Transform::from_rotation_y(values[3])
                    .with_translation(Vec3::new(values[0], values[1], values[2]))
                    .with_scale(Vec3::new(values[4], values[5], values[6])),
            }))
        }
        "set-q" => {
            let (id, values) = pair(rest)?;
            let values = numbers::<10>(values)?;
            Ok(ScriptStep::Command(Command::SetTransform {
                id: InstanceId::new(id)?,
                transform: Transform::from_arrays(
                    [values[0], values[1], values[2]],
                    [values[3], values[4], values[5], values[6]],
                    [values[7], values[8], values[9]],
                )?,
            }))
        }
        "begin" => {
            let id = parts.next().ok_or_else(|| anyhow::anyhow!("缺少实例 ID"))?;
            let kind = match parts.next() {
                Some("translate") => TransformKind::Translate,
                Some("rotate") => TransformKind::Rotate,
                Some("scale") => TransformKind::Scale,
                other => bail!("未知的变换种类 {other:?}"),
            };
            let space = match parts.next() {
                Some("world") => TransformSpace::World,
                Some("local") => TransformSpace::Local,
                other => bail!("未知的变换空间 {other:?}"),
            };
            Ok(ScriptStep::Command(Command::BeginTransform {
                id: InstanceId::new(id)?,
                kind,
                space,
            }))
        }
        "preview" => {
            let kind = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少预览种类"))?;
            let values = rest
                .split_whitespace()
                .nth(1)
                .ok_or_else(|| anyhow::anyhow!("缺少预览数值"))?;
            let delta = match kind {
                "translate" => {
                    let v = numbers::<3>(values)?;
                    TransformDelta::Translate(Vec3::new(v[0], v[1], v[2]))
                }
                "rotate" => {
                    let v = numbers::<4>(values)?;
                    TransformDelta::Rotate {
                        axis: Vec3::new(v[0], v[1], v[2]),
                        degrees: v[3],
                    }
                }
                "scale" => {
                    let v = numbers::<3>(values)?;
                    TransformDelta::Scale(Vec3::new(v[0], v[1], v[2]))
                }
                other => bail!("未知的预览种类 {other:?}"),
            };
            Ok(ScriptStep::Command(Command::PreviewTransform { delta }))
        }
        "commit" => Ok(ScriptStep::Command(Command::CommitTransform)),
        "cancel" => Ok(ScriptStep::Command(Command::CancelTransform)),
        other => bail!("未知指令 {other:?}"),
    }
}

/// 观察命令：显隐、锁定、选择、镜头、模式与拾取；都不记历史。
fn parse_view(head: &str, rest: &str) -> Result<ScriptStep> {
    let mut parts = rest.split_whitespace();
    match head {
        "visible" | "lock" => {
            let id = parts.next().ok_or_else(|| anyhow::anyhow!("缺少实例 ID"))?;
            let value = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少 true 或 false"))?;
            let flag = parse_bool(value)?;
            let id = InstanceId::new(id)?;
            Ok(ScriptStep::Command(if head == "visible" {
                Command::SetVisible { id, visible: flag }
            } else {
                Command::SetLocked { id, locked: flag }
            }))
        }
        "select" => {
            let ids = rest
                .split_whitespace()
                .map(InstanceId::new)
                .collect::<Result<Vec<_>>>()?;
            ensure!(!ids.is_empty(), "select 至少需要一个实例 ID");
            Ok(ScriptStep::Command(Command::Select { ids }))
        }
        "clear" => Ok(ScriptStep::Command(Command::ClearSelection)),
        "camera" => {
            let position = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少相机位置"))?;
            let target = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少相机目标"))?;
            let p = numbers::<3>(position)?;
            let t = numbers::<3>(target)?;
            Ok(ScriptStep::Command(Command::ViewSetCamera {
                position: Vec3::new(p[0], p[1], p[2]),
                target: Vec3::new(t[0], t[1], t[2]),
            }))
        }
        "orbit" => {
            let yaw = parts.next().ok_or_else(|| anyhow::anyhow!("缺少偏航角"))?;
            let pitch = parts.next().ok_or_else(|| anyhow::anyhow!("缺少俯仰角"))?;
            Ok(ScriptStep::Command(Command::ViewOrbit {
                yaw_degrees: yaw.parse()?,
                pitch_degrees: pitch.parse()?,
            }))
        }
        "frame" => Ok(ScriptStep::Command(Command::ViewFrame)),
        "mode" => Ok(ScriptStep::SetMode(match rest.trim() {
            "edit" => Mode::Edit,
            "run" => Mode::Run,
            other => bail!("未知模式 {other:?}"),
        })),
        "pick" => {
            let v = numbers::<2>(rest.trim())?;
            Ok(ScriptStep::Pick { x: v[0], y: v[1] })
        }
        other => bail!("未知指令 {other:?}"),
    }
}

/// 断言与输出：历史、选择、计数、世界原点、显隐、锁定、快照与备注。
fn parse_assert(head: &str, rest: &str) -> Result<ScriptStep> {
    let mut parts = rest.split_whitespace();
    match head {
        "assert-history" => {
            let undo = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少撤销条数"))?;
            let redo = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少重做条数"))?;
            Ok(ScriptStep::AssertHistory {
                undo: undo.parse()?,
                redo: redo.parse()?,
            })
        }
        "assert-selection" => Ok(ScriptStep::AssertSelection(
            rest.split_whitespace()
                .filter(|id| *id != "none")
                .map(str::to_string)
                .collect(),
        )),
        "assert-count" => Ok(ScriptStep::AssertCount(rest.trim().parse()?)),
        "assert-order" => Ok(ScriptStep::AssertOrder(
            rest.split_whitespace()
                .filter(|id| *id != "none")
                .map(str::to_string)
                .collect(),
        )),
        "assert-asset-missing" => {
            let id = parts.next().ok_or_else(|| anyhow::anyhow!("缺少资产 ID"))?;
            let flag = parse_bool(
                parts
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("缺少 true 或 false"))?,
            )?;
            Ok(ScriptStep::AssertAssetMissing {
                id: id.to_string(),
                missing: flag,
            })
        }
        "assert-asset-path" => {
            let (id, path) = pair(rest)?;
            Ok(ScriptStep::AssertAssetPath {
                id: id.to_string(),
                path: path.to_string(),
            })
        }
        "assert-translation" => {
            let id = parts.next().ok_or_else(|| anyhow::anyhow!("缺少实例 ID"))?;
            let position = parts.next().ok_or_else(|| anyhow::anyhow!("缺少位置"))?;
            Ok(ScriptStep::AssertTranslation {
                id: id.to_string(),
                position: numbers::<3>(position)?,
            })
        }
        "assert-transform" => {
            let id = parts.next().ok_or_else(|| anyhow::anyhow!("缺少实例 ID"))?;
            let values = parts
                .next()
                .ok_or_else(|| anyhow::anyhow!("缺少 9 个逗号分隔数值"))?;
            let v = numbers::<9>(values)?;
            Ok(ScriptStep::AssertTransform {
                id: id.to_string(),
                translation: [v[0], v[1], v[2]],
                rotation_degrees: [v[3], v[4], v[5]],
                scale: [v[6], v[7], v[8]],
            })
        }
        "assert-visible" | "assert-locked" => {
            let id = parts.next().ok_or_else(|| anyhow::anyhow!("缺少实例 ID"))?;
            let flag = parse_bool(
                parts
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("缺少 true 或 false"))?,
            )?;
            let id = id.to_string();
            Ok(if head == "assert-visible" {
                ScriptStep::AssertVisible { id, visible: flag }
            } else {
                ScriptStep::AssertLocked { id, locked: flag }
            })
        }
        "baseline" | "assert-baseline" => {
            let name = rest.trim();
            ensure!(!name.is_empty(), "{head} 需要基线名");
            Ok(if head == "baseline" {
                ScriptStep::CaptureBaseline(name.to_string())
            } else {
                ScriptStep::AssertBaseline(name.to_string())
            })
        }
        "assert-snap-supported" => Ok(ScriptStep::AssertSnapSupported(parse_bool(rest.trim())?)),
        "assert-snap-surface" => {
            let value = rest.trim();
            ensure!(!value.is_empty(), "assert-snap-surface 需要 <ID> 或 none");
            Ok(ScriptStep::AssertSnapSurface(
                if matches!(value, "none" | "null") {
                    None
                } else {
                    Some(value.to_string())
                },
            ))
        }
        "assert-snap-gap" => {
            let values: Vec<&str> = rest.split_whitespace().collect();
            ensure!(
                values.len() == 2,
                "assert-snap-gap 需要 <期望值> <容差>，收到 {} 项",
                values.len()
            );
            Ok(ScriptStep::AssertSnapGap {
                expected: values[0].parse()?,
                tolerance: values[1].parse()?,
            })
        }
        "assert-camera-route" => {
            let value = rest.trim();
            let status = CameraRouteStatus::parse_str(value).ok_or_else(|| {
                anyhow::anyhow!("未知路径状态 {value:?}（可选 clear/blocked-cut/invalid-endpoint）")
            })?;
            Ok(ScriptStep::AssertCameraRoute(status))
        }
        "assert-camera-route-witness" => {
            let value = rest.trim();
            ensure!(
                !value.is_empty(),
                "assert-camera-route-witness 需要 <实例 ID> 或 none"
            );
            Ok(ScriptStep::AssertCameraRouteWitness(
                if matches!(value, "none" | "null") {
                    None
                } else {
                    Some(value.to_string())
                },
            ))
        }
        "assert-camera-route-kind" => {
            let value = rest.trim();
            let kind = if matches!(value, "none" | "null") {
                None
            } else {
                Some(ClearanceKind::parse_str(value).ok_or_else(|| {
                    anyhow::anyhow!("未知路径判定 {value:?}（可选 intersection/conservative/none）")
                })?)
            };
            Ok(ScriptStep::AssertCameraRouteKind(kind))
        }
        "snapshot" => Ok(ScriptStep::Snapshot),
        "note" => Ok(ScriptStep::Note(rest.trim().to_string())),
        other => bail!("未知指令 {other:?}"),
    }
}

fn split_head(body: &str) -> (&str, &str) {
    match body.split_once(char::is_whitespace) {
        Some((head, rest)) => (head, rest.trim()),
        None => (body, ""),
    }
}

fn pair(rest: &str) -> Result<(&str, &str)> {
    let (key, value) = rest
        .split_once('=')
        .ok_or_else(|| anyhow::anyhow!("需要 <ID>=<取值> 形式"))?;
    ensure!(
        !key.trim().is_empty() && !value.trim().is_empty(),
        "键与取值都不能为空"
    );
    Ok((key.trim(), value.trim()))
}

pub(super) fn numbers<const N: usize>(value: &str) -> Result<[f32; N]> {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    ensure!(
        parts.len() == N,
        "需要 {N} 个数值，收到 {} 个：{value}",
        parts.len()
    );
    let mut out = [0.0f32; N];
    for (index, part) in parts.iter().enumerate() {
        out[index] = part
            .parse()
            .map_err(|_| anyhow::anyhow!("第 {} 个数值无法解析：{part}", index + 1))?;
    }
    Ok(out)
}

pub(super) fn parse_bool(value: &str) -> Result<bool> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        other => bail!("需要 true 或 false，收到 {other:?}"),
    }
}
