//! 手动导播：四种景别与跟随/环绕运镜的连续平滑相机控制。
//!
//! 设计要点：
//! - 景别（特写/近景/全身/远景）与运镜（跟随/环绕）是两组独立状态，改选只换目标值；
//! - 相机所有状态都是指数平滑的连续量，过渡中再次改选会从当前值继续收敛，不跳变；
//! - 跟随：方位角跟住角色朝向保持正面 3/4 构图，水平锁定角色根位置（零稳态滞后），
//!   垂直目标带低通滤波滤除步态颠簸；
//! - 环绕：方位角独立匀速旋转，中心带速度前馈跟随角色移动；
//! - 导播只读角色锚点与状态，不触碰动作状态机，切换不会中断人物动作。

use glam::{Mat4, Vec2, Vec3};

use crate::{
    camera::Camera,
    character::{CharacterAnchors, PerformanceSnapshot},
};

/// 导播相机垂直视场角（度）。
pub const FOV_Y_DEGREES: f32 = 35.0;
/// 默认跟随方位偏移：角色正面偏 22 度（正面 3/4 视角）。
pub const DEFAULT_FOLLOW_OFFSET_DEG: f32 = 22.0;
/// 默认环绕角速度（度/秒）。
pub const DEFAULT_ORBIT_SPEED_DEG: f32 = 16.0;

/// 景别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShotSize {
    /// 特写：按脸部构图，头部高度约占画面 55%。
    CloseUp,
    /// 近景：头顶到髋部。
    Medium,
    /// 全身：保留头脚，身高约占画面 80%。
    Full,
    /// 远景：人物约占画面 36%，保留舞台环境。
    Wide,
}

impl ShotSize {
    pub const ALL: [ShotSize; 4] = [
        ShotSize::CloseUp,
        ShotSize::Medium,
        ShotSize::Full,
        ShotSize::Wide,
    ];

    pub fn parse(text: &str) -> Option<Self> {
        let key: String = text
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || !c.is_ascii())
            .collect::<String>()
            .to_ascii_lowercase();
        match key.as_str() {
            "closeup" | "close" | "特写" => Some(ShotSize::CloseUp),
            "medium" | "near" | "近景" => Some(ShotSize::Medium),
            "full" | "fullbody" | "全身" => Some(ShotSize::Full),
            "wide" | "long" | "远景" => Some(ShotSize::Wide),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            ShotSize::CloseUp => "close_up",
            ShotSize::Medium => "medium",
            ShotSize::Full => "full",
            ShotSize::Wide => "wide",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            ShotSize::CloseUp => "特写",
            ShotSize::Medium => "近景",
            ShotSize::Full => "全身",
            ShotSize::Wide => "远景",
        }
    }

    /// 构图占比：特写为头高占比，其余为身高占比。
    pub fn fill_fraction(self) -> f32 {
        match self {
            ShotSize::CloseUp => 0.58,
            ShotSize::Medium => 0.74,
            ShotSize::Full => 0.80,
            ShotSize::Wide => 0.36,
        }
    }

    /// 相机俯仰角（度，正值表示相机高于目标俯视）。
    pub fn pitch_degrees(self) -> f32 {
        match self {
            ShotSize::CloseUp => 2.5,
            ShotSize::Medium => 4.0,
            ShotSize::Full => 5.0,
            ShotSize::Wide => 8.0,
        }
    }
}

/// 运镜方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TrackingMode {
    /// 跟随：相机方位跟住角色朝向，保持正面 3/4 构图，水平跟随角色移动。
    Follow,
    /// 环绕：相机方位独立自动旋转，中心随角色移动。
    Orbit,
}

impl TrackingMode {
    pub const ALL: [TrackingMode; 2] = [TrackingMode::Follow, TrackingMode::Orbit];

    pub fn parse(text: &str) -> Option<Self> {
        let key = text.trim().to_ascii_lowercase();
        match key.as_str() {
            "follow" | "跟随" => Some(TrackingMode::Follow),
            "orbit" | "环绕" => Some(TrackingMode::Orbit),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            TrackingMode::Follow => "follow",
            TrackingMode::Orbit => "orbit",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            TrackingMode::Follow => "跟随",
            TrackingMode::Orbit => "环绕",
        }
    }
}

/// 导播输出相机。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectedCamera {
    pub position: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_y_degrees: f32,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
    pub shot: ShotSize,
    pub tracking: TrackingMode,
    /// 世界方位角（度）：0 表示相机位于目标的 +Z 侧。
    pub azimuth_deg: f32,
    /// 相对角色朝向的方位角（度）：0 为正前方，正值偏向角色左侧。
    pub relative_azimuth_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    /// 本帧未滤波的期望目标高度（用于步态滤波对比）。
    pub target_y_raw: f32,
    /// 本帧未滤波的期望目标水平位置。
    pub target_xz_raw: Vec2,
}

impl DirectedCamera {
    pub fn view_projection(&self) -> Mat4 {
        Mat4::perspective_rh(
            self.fov_y_degrees.to_radians(),
            self.aspect,
            self.near,
            self.far,
        ) * Mat4::look_at_rh(self.position, self.target, self.up)
    }

    /// 转成 Stage 既有 Camera 结构（可用于旧渲染器或校验）。
    pub fn to_stage_camera(&self) -> Camera {
        Camera {
            position: self.position,
            target: self.target,
            up: self.up,
            fov_y_degrees: self.fov_y_degrees,
            aspect: self.aspect,
            near: self.near,
            far: self.far,
        }
    }

    /// 投影到 NDC（x、y ∈ [-1, 1]，z ∈ [0, 1]）；在相机后方或超出深度范围时返回 None。
    pub fn project_ndc(&self, world: Vec3) -> Option<Vec3> {
        let clip = self.view_projection() * world.extend(1.0);
        if clip.w <= 1e-4 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if !(0.0..=1.0).contains(&ndc.z) {
            return None;
        }
        Some(ndc)
    }

    /// 投影到画面 UV（x 向右、y 向下，0..1 为画面内；画面外也会返回数值）。
    pub fn project_uv(&self, world: Vec3) -> Option<Vec2> {
        let ndc = self.project_ndc(world)?;
        Some(Vec2::new(
            ndc.x * 0.5 + 0.5,
            1.0 - (ndc.y * 0.5 + 0.5),
        ))
    }

    /// 只返回画面内的投影点。
    pub fn project_in_frame(&self, world: Vec3) -> Option<Vec2> {
        let uv = self.project_uv(world)?;
        if (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y) {
            Some(uv)
        } else {
            None
        }
    }

    /// 构图指标：关键锚点的画面位置与占比。
    pub fn framing_metrics(&self, anchors: &CharacterAnchors) -> FramingMetrics {
        let ground = Vec3::new(anchors.root.x, anchors.root.y, anchors.root.z);
        let face_uv = self.project_uv(anchors.face_center);
        let head_top_uv = self.project_uv(anchors.head_top);
        let head_center_uv = self.project_uv(anchors.head_center);
        let hips_uv = self.project_uv(anchors.hips);
        let root_uv = self.project_uv(ground);
        let feet_uv = self.project_uv(anchors.feet_center);
        let head_fill = match (head_center_uv, head_top_uv) {
            (Some(center), Some(top)) => Some(2.0 * (center.y - top.y).abs()),
            _ => None,
        };
        let body_fill = match (head_top_uv, root_uv) {
            (Some(top), Some(root)) => Some((root.y - top.y).abs()),
            _ => None,
        };
        let torso_fill = match (head_top_uv, hips_uv) {
            (Some(top), Some(hips)) => Some((hips.y - top.y).abs()),
            _ => None,
        };
        let in_frame = |uv: Option<Vec2>| {
            uv.is_some_and(|uv| (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y))
        };
        let all_in_frame = in_frame(head_top_uv)
            && in_frame(root_uv)
            && in_frame(face_uv)
            && in_frame(hips_uv);
        FramingMetrics {
            shot: self.shot,
            face_uv,
            head_top_uv,
            head_center_uv,
            hips_uv,
            root_uv,
            feet_uv,
            head_fill,
            body_fill,
            torso_fill,
            all_in_frame,
        }
    }
}

/// 一次构图度量的结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FramingMetrics {
    pub shot: ShotSize,
    pub face_uv: Option<Vec2>,
    pub head_top_uv: Option<Vec2>,
    pub head_center_uv: Option<Vec2>,
    pub hips_uv: Option<Vec2>,
    /// 角色根位置（地面点）的画面 UV。
    pub root_uv: Option<Vec2>,
    pub feet_uv: Option<Vec2>,
    /// 头高（头顶到头部中心 ×2）占画面高度的比例。
    pub head_fill: Option<f32>,
    /// 身高（头顶到地面根）占画面高度的比例。
    pub body_fill: Option<f32>,
    /// 头顶到髋部的躯干跨度占画面高度的比例。
    pub torso_fill: Option<f32>,
    /// 头部、髋部、脸部与脚底根是否都在画面内。
    pub all_in_frame: bool,
}

/// 导播状态机：维护目标景别/运镜与连续平滑的相机状态。
pub struct Director {
    shot: ShotSize,
    tracking: TrackingMode,
    aspect: f32,
    follow_offset_deg: f32,
    orbit_angle_deg: f32,
    orbit_speed_deg: f32,
    orbit_paused: bool,
    pitch_offset_deg: f32,
    distance_scale: f32,
    center_xz: Vec2,
    target_y: f32,
    distance: f32,
    azimuth_deg: f32,
    pitch_deg: f32,
    initialized: bool,
    camera: DirectedCamera,
}

impl Default for Director {
    fn default() -> Self {
        Self::new()
    }
}

impl Director {
    pub fn new() -> Self {
        let camera = DirectedCamera {
            position: Vec3::new(0.0, 1.2, 3.5),
            target: Vec3::new(0.0, 0.9, 0.0),
            up: Vec3::Y,
            fov_y_degrees: FOV_Y_DEGREES,
            aspect: 16.0 / 9.0,
            near: 0.08,
            far: 150.0,
            shot: ShotSize::Full,
            tracking: TrackingMode::Follow,
            azimuth_deg: DEFAULT_FOLLOW_OFFSET_DEG,
            relative_azimuth_deg: DEFAULT_FOLLOW_OFFSET_DEG,
            pitch_deg: ShotSize::Full.pitch_degrees(),
            distance: 3.5,
            target_y_raw: 0.9,
            target_xz_raw: Vec2::ZERO,
        };
        Self {
            shot: ShotSize::Full,
            tracking: TrackingMode::Follow,
            aspect: 16.0 / 9.0,
            follow_offset_deg: DEFAULT_FOLLOW_OFFSET_DEG,
            orbit_angle_deg: DEFAULT_FOLLOW_OFFSET_DEG,
            orbit_speed_deg: DEFAULT_ORBIT_SPEED_DEG,
            orbit_paused: false,
            pitch_offset_deg: 0.0,
            distance_scale: 1.0,
            center_xz: Vec2::ZERO,
            target_y: 0.9,
            distance: 3.5,
            azimuth_deg: DEFAULT_FOLLOW_OFFSET_DEG,
            pitch_deg: ShotSize::Full.pitch_degrees(),
            initialized: false,
            camera,
        }
    }

    pub fn shot(&self) -> ShotSize {
        self.shot
    }

    pub fn tracking(&self) -> TrackingMode {
        self.tracking
    }

    pub fn camera(&self) -> DirectedCamera {
        self.camera
    }

    pub fn set_aspect(&mut self, aspect: f32) {
        if aspect.is_finite() && aspect > 0.05 {
            self.aspect = aspect;
        }
    }

    /// 改选景别：只改目标，当前平滑状态继续；过渡中再次调用会从当前位置继续收敛。
    pub fn set_shot(&mut self, shot: ShotSize) {
        self.shot = shot;
    }

    /// 改选运镜：切到环绕时从当前实际方位角起步，避免方位跳变。
    pub fn set_tracking(&mut self, tracking: TrackingMode) {
        if tracking != self.tracking {
            if tracking == TrackingMode::Orbit {
                self.orbit_angle_deg = self.azimuth_deg;
            }
            self.tracking = tracking;
        }
    }

    /// 手动拖拽调整方位：跟随模式改相对偏移，环绕模式直接拨动环绕角。
    pub fn nudge_azimuth(&mut self, delta_deg: f32) {
        if !delta_deg.is_finite() {
            return;
        }
        match self.tracking {
            TrackingMode::Follow => {
                self.follow_offset_deg = (self.follow_offset_deg + delta_deg).clamp(-150.0, 150.0);
            }
            TrackingMode::Orbit => {
                self.orbit_angle_deg = wrap_deg(self.orbit_angle_deg + delta_deg);
            }
        }
    }

    /// 手动拖拽调整俯仰偏移（叠加在景别基准俯仰上）。
    pub fn nudge_pitch(&mut self, delta_deg: f32) {
        if delta_deg.is_finite() {
            self.pitch_offset_deg = (self.pitch_offset_deg + delta_deg).clamp(-20.0, 30.0);
        }
    }

    /// 手动滚轮缩放（乘在景别基准距离上）。
    pub fn nudge_zoom(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.distance_scale = (self.distance_scale * factor).clamp(0.55, 2.2);
        }
    }

    pub fn set_orbit_speed(&mut self, deg_per_second: f32) {
        if deg_per_second.is_finite() {
            self.orbit_speed_deg = deg_per_second.clamp(0.0, 90.0);
        }
    }

    pub fn set_orbit_paused(&mut self, paused: bool) {
        self.orbit_paused = paused;
    }

    pub fn orbit_speed(&self) -> f32 {
        self.orbit_speed_deg
    }

    pub fn follow_offset_deg(&self) -> f32 {
        self.follow_offset_deg
    }

    pub fn pitch_offset_deg(&self) -> f32 {
        self.pitch_offset_deg
    }

    pub fn distance_scale(&self) -> f32 {
        self.distance_scale
    }

    /// 复位手动视图偏移（回默认 3/4 跟随、无俯仰/缩放偏移）。
    pub fn reset_view_offsets(&mut self) {
        self.follow_offset_deg = DEFAULT_FOLLOW_OFFSET_DEG;
        self.pitch_offset_deg = 0.0;
        self.distance_scale = 1.0;
    }

    /// 推进一帧导播并返回相机。
    pub fn update(
        &mut self,
        dt: f32,
        anchors: &CharacterAnchors,
        state: &PerformanceSnapshot,
    ) -> DirectedCamera {
        let dt = if dt.is_finite() {
            dt.clamp(0.0, 0.1)
        } else {
            0.0
        };
        if self.tracking == TrackingMode::Orbit && !self.orbit_paused {
            self.orbit_angle_deg = wrap_deg(self.orbit_angle_deg + self.orbit_speed_deg * dt);
        }
        let heading_deg = state.heading_yaw.to_degrees();

        let (target_xz, target_y_raw, focus_span, tau_center) = match self.shot {
            ShotSize::CloseUp => (
                Vec2::new(anchors.face_center.x, anchors.face_center.z),
                anchors.face_center.y,
                anchors.head_height.max(0.08),
                tracking_tau(self.tracking, 0.10, 0.18),
            ),
            ShotSize::Medium => (
                Vec2::new(anchors.root.x, anchors.root.z),
                (anchors.head_top.y + anchors.hips.y) * 0.5,
                (anchors.head_top.y - anchors.hips.y).max(0.2),
                tracking_tau(self.tracking, 0.12, 0.20),
            ),
            ShotSize::Full => (
                Vec2::new(anchors.root.x, anchors.root.z),
                anchors.root.y + anchors.height * 0.5,
                anchors.height.max(0.3),
                tracking_tau(self.tracking, 0.12, 0.20),
            ),
            ShotSize::Wide => (
                Vec2::new(anchors.root.x, anchors.root.z),
                anchors.root.y + anchors.height * 0.52,
                anchors.height.max(0.3),
                tracking_tau(self.tracking, 0.12, 0.20),
            ),
        };
        let tau_y = tracking_tau(self.tracking, 0.45, 0.35);
        let tau_azimuth = tracking_tau(self.tracking, 0.30, 0.16);
        const TAU_PITCH: f32 = 0.25;
        const TAU_DISTANCE: f32 = 0.20;

        let desired_azimuth = match self.tracking {
            TrackingMode::Follow => heading_deg + self.follow_offset_deg,
            TrackingMode::Orbit => self.orbit_angle_deg,
        };
        let desired_pitch = self.shot.pitch_degrees() + self.pitch_offset_deg;
        let vertical_fov = FOV_Y_DEGREES.to_radians();
        let desired_distance = (focus_span / self.shot.fill_fraction())
            / (2.0 * (vertical_fov * 0.5).tan())
            * self.distance_scale;
        let desired_distance = desired_distance.clamp(0.35, 60.0);

        if !self.initialized {
            self.center_xz = target_xz;
            self.target_y = target_y_raw;
            self.distance = desired_distance;
            self.azimuth_deg = wrap_deg(desired_azimuth);
            self.pitch_deg = desired_pitch;
            if self.tracking == TrackingMode::Orbit {
                self.orbit_angle_deg = self.azimuth_deg;
            }
            self.initialized = true;
        } else if dt > 0.0 {
            let velocity = Vec2::new(state.root_velocity.x, state.root_velocity.z);
            let alpha_center = 1.0 - (-dt / tau_center.max(1e-4)).exp();
            let goal = target_xz + velocity * tau_center;
            self.center_xz += (goal - self.center_xz) * alpha_center;
            self.target_y += (target_y_raw - self.target_y) * (1.0 - (-dt / tau_y).exp());
            self.distance +=
                (desired_distance - self.distance) * (1.0 - (-dt / TAU_DISTANCE).exp());
            let azimuth_delta = wrap_deg(desired_azimuth - self.azimuth_deg);
            self.azimuth_deg = wrap_deg(
                self.azimuth_deg
                    + azimuth_delta * (1.0 - (-dt / tau_azimuth.max(1e-4)).exp()),
            );
            self.pitch_deg +=
                (desired_pitch - self.pitch_deg) * (1.0 - (-dt / TAU_PITCH).exp());
        }

        let azimuth = self.azimuth_deg.to_radians();
        let pitch = self.pitch_deg.to_radians();
        let offset = Vec3::new(
            azimuth.sin() * pitch.cos(),
            pitch.sin(),
            azimuth.cos() * pitch.cos(),
        );
        let target = Vec3::new(self.center_xz.x, self.target_y, self.center_xz.y);
        let position = target + offset * self.distance;
        self.camera = DirectedCamera {
            position,
            target,
            up: Vec3::Y,
            fov_y_degrees: FOV_Y_DEGREES,
            aspect: self.aspect,
            near: 0.08,
            far: 150.0,
            shot: self.shot,
            tracking: self.tracking,
            azimuth_deg: self.azimuth_deg,
            relative_azimuth_deg: wrap_deg(self.azimuth_deg - heading_deg),
            pitch_deg: self.pitch_deg,
            distance: self.distance,
            target_y_raw,
            target_xz_raw: target_xz,
        };
        self.camera
    }
}

fn tracking_tau(tracking: TrackingMode, follow: f32, orbit: f32) -> f32 {
    match tracking {
        TrackingMode::Follow => follow,
        TrackingMode::Orbit => orbit,
    }
}

/// 把角度归一化到 (-180, 180]。
pub fn wrap_deg(deg: f32) -> f32 {
    if !deg.is_finite() {
        return 0.0;
    }
    let mut wrapped = deg.rem_euclid(360.0);
    if wrapped > 180.0 {
        wrapped -= 360.0;
    }
    wrapped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_deg_maps_to_half_open_range() {
        assert!((wrap_deg(370.0) - 10.0).abs() < 1e-4);
        assert!((wrap_deg(-190.0) - 170.0).abs() < 1e-4);
        assert!((wrap_deg(180.0) - 180.0).abs() < 1e-4);
        assert_eq!(wrap_deg(f32::INFINITY), 0.0);
    }

    #[test]
    fn parse_shot_and_tracking_labels() {
        assert_eq!(ShotSize::parse("close_up"), Some(ShotSize::CloseUp));
        assert_eq!(ShotSize::parse("特写"), Some(ShotSize::CloseUp));
        assert_eq!(ShotSize::parse("medium"), Some(ShotSize::Medium));
        assert_eq!(ShotSize::parse("全身"), Some(ShotSize::Full));
        assert_eq!(ShotSize::parse("wide"), Some(ShotSize::Wide));
        assert_eq!(ShotSize::parse("unknown"), None);
        assert_eq!(TrackingMode::parse("跟随"), Some(TrackingMode::Follow));
        assert_eq!(TrackingMode::parse("orbit"), Some(TrackingMode::Orbit));
    }
}
