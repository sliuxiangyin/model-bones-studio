//! 角色动作状态机：待机、行走、停止、转身、挥手，以及每帧蒙皮调色板与锚点。

use anyhow::Result;
use glam::{Mat4, Quat, Vec3, Vec4};

use super::{
    asset::{CharacterAsset, LocalTrs},
    clip,
    rig::HumanoidRole,
};

/// 挥手总时长（秒）：抬臂、来回摆动、放下。
pub const WAVE_DURATION: f32 = 2.6;
/// 原地转身 180 度所需时间（秒）。
pub const TURN_DURATION: f32 = 1.15;
/// 从静止加速到全速行走的时间（秒）。
const ACCEL_SECONDS: f32 = 0.28;

/// 动作指令（界面按钮与演示脚本共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PerformanceCommand {
    Idle,
    Walk,
    Stop,
    Turn,
    Wave,
}

impl PerformanceCommand {
    pub const ALL: [PerformanceCommand; 5] = [
        PerformanceCommand::Idle,
        PerformanceCommand::Walk,
        PerformanceCommand::Stop,
        PerformanceCommand::Turn,
        PerformanceCommand::Wave,
    ];

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "idle" | "stand" | "待机" => Some(PerformanceCommand::Idle),
            "walk" | "行走" | "走" => Some(PerformanceCommand::Walk),
            "stop" | "停止" | "停" => Some(PerformanceCommand::Stop),
            "turn" | "转身" => Some(PerformanceCommand::Turn),
            "wave" | "挥手" => Some(PerformanceCommand::Wave),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            PerformanceCommand::Idle => "idle",
            PerformanceCommand::Walk => "walk",
            PerformanceCommand::Stop => "stop",
            PerformanceCommand::Turn => "turn",
            PerformanceCommand::Wave => "wave",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            PerformanceCommand::Idle => "待机",
            PerformanceCommand::Walk => "走",
            PerformanceCommand::Stop => "停",
            PerformanceCommand::Turn => "转身",
            PerformanceCommand::Wave => "挥手",
        }
    }
}

/// 当前动作状态（用于状态栏与证据记录）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Walking,
    Stopping,
    Turning,
    Waving,
}

impl Activity {
    pub fn code(self) -> &'static str {
        match self {
            Activity::Idle => "idle",
            Activity::Walking => "walking",
            Activity::Stopping => "stopping",
            Activity::Turning => "turning",
            Activity::Waving => "waving",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Activity::Idle => "待机",
            Activity::Walking => "行走",
            Activity::Stopping => "停止中",
            Activity::Turning => "转身中",
            Activity::Waving => "挥手中",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TurnState {
    elapsed: f32,
    start_yaw: f32,
    resume_walk: bool,
}

#[derive(Debug, Clone, Copy)]
struct RoleNodes {
    hips: usize,
    head: usize,
    left_foot: usize,
    right_foot: usize,
    left_toe: Option<usize>,
    right_toe: Option<usize>,
    right_shoulder: Option<usize>,
    right_upper_arm: usize,
    right_fore_arm: usize,
    right_hand: usize,
}

/// 每帧供导播与报告使用的状态快照。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerformanceSnapshot {
    pub activity: Activity,
    /// 世界根位置（脚底地面点）。
    pub position: Vec3,
    /// 朝向角（弧度，0 面向 +Z）。
    pub heading_yaw: f32,
    pub speed_mps: f32,
    /// 行走片段混合权重（含转身踏步权重）。
    pub walk_weight: f32,
    /// 当前转身进度 0..1；未转身时为 0。
    pub turn_progress: f32,
    /// 挥手抬臂幅度 0..1。
    pub wave_amount: f32,
    pub idle_time: f32,
    pub walk_time: f32,
    /// 本帧地面位移速度（世界向量）。
    pub root_velocity: Vec3,
    pub walking_target: bool,
}

/// 角色关键点世界坐标（供导播构图、灯光与报告使用）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharacterAnchors {
    /// 角色根位置（地面点）。
    pub root: Vec3,
    pub hips: Vec3,
    pub head_center: Vec3,
    /// 脸部中心（头部网格中心略靠前）。
    pub face_center: Vec3,
    pub head_top: Vec3,
    pub feet_center: Vec3,
    pub feet_y: f32,
    pub left_foot: Vec3,
    pub right_foot: Vec3,
    pub right_shoulder: Vec3,
    pub right_hand: Vec3,
    /// 头顶到地面根的高度（随动作细微起伏）。
    pub height: f32,
    pub head_height: f32,
    pub facing: Vec3,
}

/// 一帧的角色姿态输出。
#[derive(Debug, Clone)]
pub struct PerformanceFrame {
    /// 世界空间蒙皮调色板（已含模型矩阵），长度等于资产关节数。
    pub palette: Vec<Mat4>,
    pub model: Mat4,
    pub anchors: CharacterAnchors,
    pub state: PerformanceSnapshot,
}

/// 角色动作状态机与姿态采样器。
pub struct Performance {
    walk_speed: f32,
    scale: f32,
    rest_min_y: f32,
    position: Vec3,
    heading_yaw: f32,
    speed: f32,
    root_velocity: Vec3,
    activity: Activity,
    walking_target: bool,
    idle_time: f32,
    walk_time: f32,
    walk_weight: f32,
    turn: Option<TurnState>,
    wave_elapsed: Option<f32>,
    parents: Vec<Option<usize>>,
    rest_locals: Vec<LocalTrs>,
    locals_idle: Vec<LocalTrs>,
    locals_walk: Vec<LocalTrs>,
    locals_blend: Vec<LocalTrs>,
    worlds: Vec<Mat4>,
    roles: RoleNodes,
}

impl Performance {
    pub fn new(asset: &CharacterAsset) -> Result<Self> {
        let rig = &asset.rig;
        let roles = RoleNodes {
            hips: rig.require(HumanoidRole::Hips)?,
            head: rig.require(HumanoidRole::Head)?,
            left_foot: rig.require(HumanoidRole::LeftFoot)?,
            right_foot: rig.require(HumanoidRole::RightFoot)?,
            left_toe: rig.node(HumanoidRole::LeftToe),
            right_toe: rig.node(HumanoidRole::RightToe),
            right_shoulder: rig.node(HumanoidRole::RightShoulder),
            right_upper_arm: rig.require(HumanoidRole::RightUpperArm)?,
            right_fore_arm: rig.require(HumanoidRole::RightForeArm)?,
            right_hand: rig.require(HumanoidRole::RightHand)?,
        };
        let rest_locals = asset.rest_locals();
        let parents = asset.parents();
        let worlds = clip::compute_world(&parents, &rest_locals);
        Ok(Self {
            walk_speed: asset.walk_speed_world,
            scale: asset.model_scale,
            rest_min_y: asset.rest_min_y,
            position: Vec3::ZERO,
            heading_yaw: 0.0,
            speed: 0.0,
            root_velocity: Vec3::ZERO,
            activity: Activity::Idle,
            walking_target: false,
            idle_time: 0.0,
            walk_time: 0.0,
            walk_weight: 0.0,
            turn: None,
            wave_elapsed: None,
            parents,
            rest_locals: rest_locals.clone(),
            locals_idle: rest_locals.clone(),
            locals_walk: rest_locals.clone(),
            locals_blend: rest_locals,
            worlds,
            roles,
        })
    }

    /// 立即重置到原点、面向 +Z、静止待机。
    pub fn reset(&mut self, asset: &CharacterAsset) {
        self.position = Vec3::ZERO;
        self.heading_yaw = 0.0;
        self.speed = 0.0;
        self.root_velocity = Vec3::ZERO;
        self.activity = Activity::Idle;
        self.walking_target = false;
        self.idle_time = 0.0;
        self.walk_time = 0.0;
        self.walk_weight = 0.0;
        self.turn = None;
        self.wave_elapsed = None;
        self.rest_locals = asset.rest_locals();
        self.locals_idle = self.rest_locals.clone();
        self.locals_walk = self.rest_locals.clone();
        self.locals_blend = self.rest_locals.clone();
        self.worlds = clip::compute_world(&self.parents, &self.rest_locals);
    }

    /// 放置角色到指定世界位置与朝向（不影响动作状态机内部进度）。
    pub fn place(&mut self, position: Vec3, heading_yaw: f32) {
        self.position = Vec3::new(position.x, position.y, position.z);
        self.heading_yaw = normalize_angle(heading_yaw);
        self.root_velocity = Vec3::ZERO;
    }

    pub fn position(&self) -> Vec3 {
        self.position
    }

    pub fn heading_yaw(&self) -> f32 {
        self.heading_yaw
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn activity(&self) -> Activity {
        self.activity
    }

    pub fn is_waving(&self) -> bool {
        self.wave_elapsed.is_some()
    }

    pub fn is_turning(&self) -> bool {
        self.turn.is_some()
    }

    /// 发出动作指令；相机切换不会触碰这里，人物动作保持连续。
    pub fn command(&mut self, command: PerformanceCommand) {
        match command {
            PerformanceCommand::Idle => {
                self.walking_target = false;
                self.turn = None;
                self.wave_elapsed = None;
            }
            PerformanceCommand::Walk => {
                self.walking_target = true;
                self.wave_elapsed = None;
            }
            PerformanceCommand::Stop => {
                self.walking_target = false;
            }
            PerformanceCommand::Turn => {
                if self.turn.is_none() {
                    let resume_walk = self.walking_target || self.speed > 0.25;
                    self.turn = Some(TurnState {
                        elapsed: 0.0,
                        start_yaw: self.heading_yaw,
                        resume_walk,
                    });
                    self.walking_target = resume_walk;
                }
            }
            PerformanceCommand::Wave => {
                self.walking_target = false;
                self.wave_elapsed = Some(0.0);
            }
        }
    }

    /// 推进 dt 秒并生成一帧姿态。
    pub fn update(&mut self, asset: &CharacterAsset, dt: f32) -> PerformanceFrame {
        let dt = dt.clamp(0.0, 0.1);
        let previous_position = self.position;

        // 1. 转身推进（平滑起止的 180 度旋转）。
        let mut finished_turn: Option<bool> = None;
        if let Some(turn) = self.turn.as_mut() {
            turn.elapsed += dt;
            let progress = (turn.elapsed / TURN_DURATION).clamp(0.0, 1.0);
            let eased = smootherstep(progress);
            self.heading_yaw = normalize_angle(turn.start_yaw + std::f32::consts::PI * eased);
            if turn.elapsed >= TURN_DURATION {
                finished_turn = Some(turn.resume_walk);
                self.heading_yaw = normalize_angle(turn.start_yaw + std::f32::consts::PI);
            }
        }
        if let Some(resume_walk) = finished_turn {
            self.turn = None;
            self.walking_target = resume_walk;
        }
        let turning = self.turn.is_some();

        // 2. 速度与位移（转身期间原地踏步不位移）。
        let target_speed = if self.walking_target && !turning {
            self.walk_speed
        } else {
            0.0
        };
        let rate = (self.walk_speed.max(0.05)) / ACCEL_SECONDS;
        let difference = target_speed - self.speed;
        let step = rate * dt;
        self.speed = if difference.abs() <= step {
            target_speed
        } else {
            self.speed + difference.signum() * step
        }
        .clamp(0.0, self.walk_speed.max(0.0));
        if !turning && self.speed > 0.0 {
            let forward = Quat::from_rotation_y(self.heading_yaw) * Vec3::Z;
            self.position += forward * self.speed * dt;
        }
        self.root_velocity = if dt > 1e-4 {
            (self.position - previous_position) / dt
        } else {
            Vec3::ZERO
        };

        // 3. 片段时间与混合权重。
        self.idle_time += dt;
        let turn_progress = self
            .turn
            .as_ref()
            .map(|turn| (turn.elapsed / TURN_DURATION).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        let turn_step_weight = if turning {
            (std::f32::consts::PI * turn_progress).sin().max(0.0) * 0.78
        } else {
            0.0
        };
        let walk_play_rate = if turning {
            0.9
        } else if self.walk_speed > 1e-4 {
            self.speed / self.walk_speed
        } else {
            0.0
        };
        self.walk_time += dt * walk_play_rate;
        let speed_weight = if turning {
            0.0
        } else {
            (self.speed / self.walk_speed.max(1e-4)).clamp(0.0, 1.0)
        };
        self.walk_weight = speed_weight.max(turn_step_weight);

        // 4. 采样并混合基础姿态。
        if let Some(idle) = asset.idle() {
            clip::sample_pose(
                idle,
                self.idle_time,
                &self.rest_locals,
                &mut self.locals_idle,
            );
        } else {
            self.locals_idle.copy_from_slice(&self.rest_locals);
        }
        clip::sample_pose(
            asset.walk(),
            self.walk_time,
            &self.rest_locals,
            &mut self.locals_walk,
        );
        clip::blend_poses(
            &self.locals_idle,
            &self.locals_walk,
            self.walk_weight,
            &mut self.locals_blend,
        );
        self.worlds = clip::compute_world(&self.parents, &self.locals_blend);

        // 5. 挥手叠加（世界空间增量旋转，逐骨更新）。
        let mut wave_amount = 0.0f32;
        if let Some(elapsed) = self.wave_elapsed {
            let (raise, swing) = wave_envelope(elapsed);
            wave_amount = raise;
            if raise > 1e-4 {
                self.apply_wave_overlay(raise, swing);
            }
        }

        // 6. 模型矩阵、锚点与蒙皮调色板。
        let rotation = Quat::from_rotation_y(self.heading_yaw);
        let origin = Vec3::new(
            self.position.x,
            self.position.y - self.rest_min_y * self.scale,
            self.position.z,
        );
        let model =
            Mat4::from_scale_rotation_translation(Vec3::splat(self.scale), rotation, origin);
        let anchors = self.compute_anchors(asset, model, rotation);
        let palette =
            clip::joint_palette(&asset.joint_nodes, &asset.inverse_bind, &self.worlds, model);

        // 7. 状态与快照。
        self.activity = if self.turn.is_some() {
            Activity::Turning
        } else if self.speed > 0.04 {
            if self.walking_target {
                Activity::Walking
            } else {
                Activity::Stopping
            }
        } else if self.wave_elapsed.is_some() {
            Activity::Waving
        } else {
            Activity::Idle
        };
        let snapshot = PerformanceSnapshot {
            activity: self.activity,
            position: self.position,
            heading_yaw: self.heading_yaw,
            speed_mps: self.speed,
            walk_weight: self.walk_weight,
            turn_progress,
            wave_amount,
            idle_time: self.idle_time,
            walk_time: self.walk_time,
            root_velocity: self.root_velocity,
            walking_target: self.walking_target,
        };

        // 8. 推进挥手计时（本帧姿态已经按旧 elapsed 采样完成）。
        if let Some(elapsed) = self.wave_elapsed {
            let next = elapsed + dt;
            self.wave_elapsed = if next >= WAVE_DURATION {
                None
            } else {
                Some(next)
            };
        }

        PerformanceFrame {
            palette,
            model,
            anchors,
            state: snapshot,
        }
    }

    fn apply_wave_overlay(&mut self, raise: f32, swing: f32) {
        let upper = self.roles.right_upper_arm;
        let fore = self.roles.right_fore_arm;
        let hand = self.roles.right_hand;
        // 资产空间面向 +Z、右侧为 -X：绕 +Z 负向旋转把右臂从下垂抬到右上方。
        let upper_delta = Quat::from_rotation_z(-118.0f32.to_radians() * raise);
        self.apply_world_delta(upper, upper_delta);
        let fore_delta = Quat::from_rotation_z((-68.0f32.to_radians() + swing * 0.26) * raise);
        self.apply_world_delta(fore, fore_delta);
        let hand_delta = Quat::from_rotation_z(swing * 0.50 * raise);
        self.apply_world_delta(hand, hand_delta);
    }

    /// 给节点施加世界空间（资产空间）增量旋转：local' = (P^-1 D P) local，
    /// 其中 P 是父节点当前世界旋转；施加后重算全部节点世界矩阵。
    fn apply_world_delta(&mut self, node: usize, delta_world: Quat) {
        let parent_rotation = match self.parents.get(node).copied().flatten() {
            Some(parent) => self
                .worlds
                .get(parent)
                .map(|matrix| rotation_of(*matrix))
                .unwrap_or(Quat::IDENTITY),
            None => Quat::IDENTITY,
        };
        let local_delta = parent_rotation.inverse() * delta_world * parent_rotation;
        if let Some(local) = self.locals_blend.get_mut(node) {
            local.rotation = (local_delta * local.rotation).normalize();
        }
        self.worlds = clip::compute_world(&self.parents, &self.locals_blend);
    }

    fn compute_anchors(
        &self,
        asset: &CharacterAsset,
        model: Mat4,
        rotation: Quat,
    ) -> CharacterAnchors {
        let joint_position = |node: usize| -> Vec3 {
            self.worlds
                .get(node)
                .map(|matrix| matrix.w_axis.truncate())
                .unwrap_or(Vec3::ZERO)
        };
        let joint_world = |node: usize| -> Vec3 { model.transform_point3(joint_position(node)) };
        let local_point = |node: usize, local: Vec3| -> Vec3 {
            let Some(matrix) = self.worlds.get(node).copied() else {
                return model.transform_point3(Vec3::ZERO);
            };
            let point = matrix * Vec4::new(local.x, local.y, local.z, 1.0);
            model.transform_point3(point.truncate())
        };

        let head_center = local_point(self.roles.head, asset.head_local_center);
        let face_center = local_point(self.roles.head, asset.head_local_face);
        let head_top = local_point(self.roles.head, asset.head_local_top);
        let hips = joint_world(self.roles.hips);
        let left_foot = joint_world(self.roles.left_foot);
        let right_foot = joint_world(self.roles.right_foot);
        let mut feet_y = left_foot.y.min(right_foot.y);
        if let Some(toe) = self.roles.left_toe {
            feet_y = feet_y.min(joint_world(toe).y);
        }
        if let Some(toe) = self.roles.right_toe {
            feet_y = feet_y.min(joint_world(toe).y);
        }
        let feet_center = Vec3::new(
            (left_foot.x + right_foot.x) * 0.5,
            feet_y,
            (left_foot.z + right_foot.z) * 0.5,
        );
        let right_hand = joint_world(self.roles.right_hand);
        let right_shoulder = joint_world(
            self.roles
                .right_shoulder
                .unwrap_or(self.roles.right_upper_arm),
        );
        let root = Vec3::new(self.position.x, self.position.y, self.position.z);
        let height = (head_top.y - root.y).max(0.1);
        CharacterAnchors {
            root,
            hips,
            head_center,
            face_center,
            head_top,
            feet_center,
            feet_y,
            left_foot,
            right_foot,
            right_shoulder,
            right_hand,
            height,
            head_height: asset.head_height_native * self.scale,
            facing: rotation * Vec3::Z,
        }
    }
}

/// 挥手包络：返回（抬臂幅度 0..1，摆动相位 -1..1）。
fn wave_envelope(elapsed: f32) -> (f32, f32) {
    let rise = smoothstep(0.0, 0.35, elapsed);
    let fall = 1.0 - smoothstep(WAVE_DURATION - 0.45, WAVE_DURATION, elapsed);
    let raise = rise * fall;
    let swing = if elapsed > 0.35 && elapsed < WAVE_DURATION - 0.45 {
        ((elapsed - 0.35) * std::f32::consts::TAU * 1.45).sin()
    } else {
        0.0
    };
    (raise, swing)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= f32::EPSILON {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smootherstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// 把角度归一化到 (-PI, PI]。
pub fn normalize_angle(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    let mut wrapped = angle.rem_euclid(std::f32::consts::TAU);
    if wrapped > std::f32::consts::PI {
        wrapped -= std::f32::consts::TAU;
    }
    wrapped
}

/// 从矩阵提取旋转（去掉缩放）。
fn rotation_of(matrix: Mat4) -> Quat {
    let (_, rotation, _) = matrix.to_scale_rotation_translation();
    if rotation.length_squared() > 1e-12 {
        rotation.normalize()
    } else {
        Quat::IDENTITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smootherstep_endpoints_and_midpoint() {
        assert_eq!(smootherstep(0.0), 0.0);
        assert_eq!(smootherstep(1.0), 1.0);
        assert!((smootherstep(0.5) - 0.5).abs() < 1e-6);
        assert!(smootherstep(0.25) < 0.25);
        assert!(smootherstep(0.75) > 0.75);
    }

    #[test]
    fn angle_normalization_wraps_to_short_range() {
        use std::f32::consts::PI;
        assert!((normalize_angle(3.0 * PI) - PI).abs() < 1e-5);
        assert!((normalize_angle(-PI / 2.0) + PI / 2.0).abs() < 1e-6);
        assert_eq!(normalize_angle(f32::NAN), 0.0);
    }

    #[test]
    fn wave_envelope_rises_swings_and_returns() {
        let (raise0, swing0) = wave_envelope(0.0);
        assert_eq!(raise0, 0.0);
        assert_eq!(swing0, 0.0);
        let (raise, swing) = wave_envelope(0.8);
        assert!(raise > 0.95);
        let (_, swing_late) = wave_envelope(1.2);
        assert!(swing.abs() <= 1.0 && swing_late.abs() <= 1.0);
        assert!((swing - swing_late).abs() > 0.1);
        let (raise_end, _) = wave_envelope(WAVE_DURATION);
        assert!(raise_end < 1e-4);
    }
}
