//! 机位切换的净空与连续路径规划（A63）。
//!
//! 终点的近裁锥体被几何占用时判为无效终点：不改动任何相机、活动机位、画幅与过渡
//! 状态，只写入提示。端点有效但过渡路径被占用时采用明确切镜（不生成中间穿墙帧），
//! 同样写入提示。零时长切换只检查端点净空，本身就是明确切镜。

use anyhow::{Result, anyhow, ensure};

use crate::{
    camera::{
        Camera, CameraMode, CameraPose, OutputAspect, camera_from_preset, validate_camera_preset,
    },
    spatial::{ClearanceKind, ClearanceWitness, PathVerdict, check_path, pose_hits},
};

use super::{
    CommandEffect, EditorSession, UNCHANGED,
    camera::{CameraTransition, DEFAULT_TRANSITION_SECS},
    view::depth_range,
};

/// 路径检测状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraRouteStatus {
    Clear,
    BlockedCut,
    InvalidEndpoint,
}

impl CameraRouteStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::BlockedCut => "blocked-cut",
            Self::InvalidEndpoint => "invalid-endpoint",
        }
    }

    pub fn parse_str(value: &str) -> Option<Self> {
        match value {
            "clear" => Some(Self::Clear),
            "blocked-cut" | "blocked_cut" => Some(Self::BlockedCut),
            "invalid-endpoint" | "invalid_endpoint" => Some(Self::InvalidEndpoint),
            _ => None,
        }
    }
}

/// 实际采取的切换动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraRouteAction {
    Transition,
    DirectCut,
    BlockedCut,
    Rejected,
}

impl CameraRouteAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Transition => "transition",
            Self::DirectCut => "direct-cut",
            Self::BlockedCut => "blocked-cut",
            Self::Rejected => "rejected",
        }
    }
}

/// 一次机位路径查询/切换的完整结果。
#[derive(Debug, Clone, PartialEq)]
pub struct CameraRouteReport {
    pub target_id: String,
    pub status: CameraRouteStatus,
    pub action: CameraRouteAction,
    pub path_checked: bool,
    pub intervals: usize,
    pub duration_secs: f32,
    pub witness: Option<ClearanceWitness>,
    pub message: String,
}

impl CameraRouteReport {
    pub fn summary(&self) -> String {
        let witness = match &self.witness {
            Some(witness) => format!("{}@t={:.4}", witness.label(), witness.time),
            None => "无".to_string(),
        };
        let certainty = self
            .witness
            .as_ref()
            .map(|witness| witness.kind.as_str())
            .unwrap_or("none");
        format!(
            "目标={} 状态={} 动作={} 路径检查={} 区间={} 时长={:.3} 见证={} 判定={} 提示={}",
            self.target_id,
            self.status.as_str(),
            self.action.as_str(),
            self.path_checked,
            self.intervals,
            self.duration_secs,
            witness,
            certainty,
            self.message
        )
    }

    pub fn certainty(&self) -> Option<ClearanceKind> {
        self.witness.as_ref().map(|witness| witness.kind)
    }
}

/// 切换规划：包含目标相机、起始姿态与路径报告。
pub(super) struct SwitchPlan {
    pub target_id: String,
    pub target_camera: Camera,
    pub target_pose: CameraPose,
    pub from_pose: CameraPose,
    pub target_aspect: f32,
    pub preset_aspect: Option<OutputAspect>,
    pub mode: CameraMode,
    pub target_object: Option<String>,
    pub explicit_clip: bool,
    pub duration: f32,
    pub route: CameraRouteReport,
}

pub(super) fn plan_switch(
    session: &EditorSession,
    id: &str,
    transition_secs: Option<f32>,
) -> Result<SwitchPlan> {
    let config = session.camera_config()?;
    let preset = config
        .get(id)
        .cloned()
        .ok_or_else(|| anyhow!("机位 {id} 不存在，无法切换"))?;
    validate_camera_preset(&preset)?;
    let duration = match transition_secs.or(preset.transition_secs) {
        Some(seconds) => seconds,
        None => DEFAULT_TRANSITION_SECS,
    };
    ensure!(
        duration.is_finite() && duration >= 0.0,
        "机位切换过渡时长必须是非负有限值，收到 {duration}"
    );
    let previous_aspect = session.camera.aspect;
    let target_aspect = match preset.aspect {
        Some(aspect) => aspect.ratio(),
        None => {
            if session.viewport_size.0 > 0 && session.viewport_size.1 > 0 {
                session.viewport_size.0 as f32 / session.viewport_size.1 as f32
            } else {
                previous_aspect
            }
        }
    };
    let mut target_camera = camera_from_preset(&preset, target_aspect)?;
    let explicit_clip = preset.near.is_some() && preset.far.is_some();
    let mut target_pose = CameraPose::from_camera(&target_camera);
    if !explicit_clip {
        let (near, far) = depth_range(target_camera.position, &session.scene.bounds());
        target_pose.near = near;
        target_pose.far = far;
        target_camera.near = near;
        target_camera.far = far;
        target_camera.validate()?;
    }
    let from_pose = CameraPose::from_camera(&session.camera);
    let index = session.spatial_index()?;

    let route = if let Some(mut witness) = pose_hits(&index, &target_pose, target_aspect) {
        witness.time = 1.0;
        let message = format!(
            "目标机位 {id} 无效：近裁面被 {} 占用，保留最后可用机位",
            witness.label()
        );
        CameraRouteReport {
            target_id: id.to_string(),
            status: CameraRouteStatus::InvalidEndpoint,
            action: CameraRouteAction::Rejected,
            path_checked: false,
            intervals: 0,
            duration_secs: duration,
            witness: Some(witness),
            message,
        }
    } else if duration <= 0.0 {
        CameraRouteReport {
            target_id: id.to_string(),
            status: CameraRouteStatus::Clear,
            action: CameraRouteAction::DirectCut,
            path_checked: false,
            intervals: 0,
            duration_secs: duration,
            witness: None,
            message: format!("机位 {id} 端点净空，直接切换（无过渡路径）"),
        }
    } else {
        match check_path(&index, &from_pose, &target_pose, target_aspect) {
            PathVerdict::Clear { intervals } => CameraRouteReport {
                target_id: id.to_string(),
                status: CameraRouteStatus::Clear,
                action: CameraRouteAction::Transition,
                path_checked: true,
                intervals,
                duration_secs: duration,
                witness: None,
                message: format!("机位 {id} 连续路径净空，允许过渡"),
            },
            PathVerdict::Blocked { witness, intervals } => {
                let message = match witness.kind {
                    ClearanceKind::Intersection => format!(
                        "机位 {id} 路径受阻：t={:.3} 命中 {}，已切镜（不沿受阻路径穿墙）",
                        witness.time,
                        witness.label()
                    ),
                    ClearanceKind::Conservative => format!(
                        "机位 {id} 路径无法确认净空（保守判定）：t={:.3} 候选 {}，已安全切镜",
                        witness.time,
                        witness.label()
                    ),
                };
                CameraRouteReport {
                    target_id: id.to_string(),
                    status: CameraRouteStatus::BlockedCut,
                    action: CameraRouteAction::BlockedCut,
                    path_checked: true,
                    intervals,
                    duration_secs: duration,
                    witness: Some(witness.clone()),
                    message,
                }
            }
        }
    };

    Ok(SwitchPlan {
        target_id: id.to_string(),
        target_camera,
        target_pose,
        from_pose,
        target_aspect,
        preset_aspect: preset.aspect,
        mode: preset.mode,
        target_object: preset.target_object.clone(),
        explicit_clip,
        duration,
        route,
    })
}

pub(super) fn apply_switch_plan(
    session: &mut EditorSession,
    plan: SwitchPlan,
) -> Result<CommandEffect> {
    let route = plan.route.clone();
    session.last_camera_route = Some(route.clone());
    if route.status == CameraRouteStatus::InvalidEndpoint {
        session.camera_warning = Some(route.message);
        return Ok(UNCHANGED);
    }
    let target_id = plan.target_id.clone();
    session.camera_output_aspect = plan.preset_aspect;
    session.camera.aspect = plan.target_aspect;
    session.active_camera = Some(target_id.clone());
    session.observe_mode = plan.mode;
    session.target_object = plan.target_object.clone();
    session.explicit_clip = plan.explicit_clip;
    session.camera_warning = None;
    match route.action {
        CameraRouteAction::Transition => {
            session.transition = Some(CameraTransition {
                target_id,
                from: plan.from_pose,
                to: plan.target_pose,
                to_camera: plan.target_camera,
                elapsed_secs: 0.0,
                duration_secs: f64::from(plan.duration),
            });
            session.camera.validate()?;
        }
        CameraRouteAction::DirectCut | CameraRouteAction::BlockedCut => {
            session.transition = None;
            session.camera = plan.target_camera;
            session.camera.aspect = plan.target_aspect;
            if session.observe_mode == CameraMode::Target {
                session.refresh_target_observation();
            }
            if route.status == CameraRouteStatus::BlockedCut {
                let warning = route.message.clone();
                session.camera_warning = Some(match session.camera_warning.take() {
                    Some(existing) => format!("{warning}；{existing}"),
                    None => warning,
                });
            }
        }
        CameraRouteAction::Rejected => unreachable!("无效终点已在上面提前返回"),
    }
    Ok(CommandEffect {
        model_changed: true,
        history_pushed: false,
    })
}
