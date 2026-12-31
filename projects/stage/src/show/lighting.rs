//! 舞台灯光：可调聚光灯（主光，跟随人物并投射阴影）与冷色补光。

use glam::{Mat4, Vec3};

/// 聚光灯外锥半角默认值（度）；界面调节外锥角度，内锥按比例收窄做柔和过渡。
pub const DEFAULT_KEY_ANGLE_DEG: f32 = 34.0;
/// 聚光灯默认相对人物朝向的方位角（度，0 为正前方）。
pub const DEFAULT_KEY_AZIMUTH_DEG: f32 = -34.0;
/// 聚光灯默认俯仰角（度）。
pub const DEFAULT_KEY_ELEVATION_DEG: f32 = 42.0;
/// 聚光灯默认到人物中心的距离（米）。
pub const DEFAULT_KEY_DISTANCE_M: f32 = 5.5;
/// 补光默认强度。
pub const DEFAULT_FILL_INTENSITY: f32 = 0.55;

/// 舞台灯光参数（界面滑条与演示脚本共用）。
#[derive(Debug, Clone, PartialEq)]
pub struct StageLighting {
    pub key_enabled: bool,
    /// 聚光灯强度（相对单位，1.0 为基准曝光）。
    pub key_intensity: f32,
    /// 聚光灯外锥全角（度，8~80）。
    pub key_angle_deg: f32,
    /// 聚光灯方位角（度，相对人物朝向，0 为正前方，负值偏人物右侧/画面左侧）。
    pub key_azimuth_deg: f32,
    /// 聚光灯俯仰角（度，向上为正）。
    pub key_elevation_deg: f32,
    /// 聚光灯到人物中心的距离（米）。
    pub key_distance_m: f32,
    /// 聚光灯颜色（线性 RGB）。
    pub key_color: [f32; 3],
    pub fill_enabled: bool,
    /// 补光强度。
    pub fill_intensity: f32,
    /// 补光方位角（度，相对人物朝向）。
    pub fill_azimuth_deg: f32,
    /// 补光俯仰角（度）。
    pub fill_elevation_deg: f32,
    pub fill_color: [f32; 3],
    /// 环境底光强度。
    pub ambient_intensity: f32,
    /// 背景亮度系数。
    pub background_intensity: f32,
    /// 地面亮度系数。
    pub floor_intensity: f32,
}

impl Default for StageLighting {
    fn default() -> Self {
        Self {
            key_enabled: true,
            key_intensity: 1.75,
            key_angle_deg: DEFAULT_KEY_ANGLE_DEG,
            key_azimuth_deg: DEFAULT_KEY_AZIMUTH_DEG,
            key_elevation_deg: DEFAULT_KEY_ELEVATION_DEG,
            key_distance_m: DEFAULT_KEY_DISTANCE_M,
            key_color: [1.0, 0.92, 0.82],
            fill_enabled: true,
            fill_intensity: DEFAULT_FILL_INTENSITY,
            fill_azimuth_deg: 118.0,
            fill_elevation_deg: 18.0,
            fill_color: [0.52, 0.68, 1.0],
            ambient_intensity: 0.14,
            background_intensity: 1.0,
            floor_intensity: 1.0,
        }
    }
}

impl StageLighting {
    /// 把强度/角度限制在合法范围，非法值回到默认值。
    pub fn sanitize(&mut self) {
        let clamp_or = |value: f32, low: f32, high: f32, default: f32| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                default
            }
        };
        self.key_intensity = clamp_or(self.key_intensity, 0.0, 4.0, 1.75);
        self.key_angle_deg = clamp_or(self.key_angle_deg, 8.0, 80.0, DEFAULT_KEY_ANGLE_DEG);
        self.key_azimuth_deg =
            clamp_or(self.key_azimuth_deg, -180.0, 180.0, DEFAULT_KEY_AZIMUTH_DEG);
        self.key_elevation_deg =
            clamp_or(self.key_elevation_deg, 6.0, 82.0, DEFAULT_KEY_ELEVATION_DEG);
        self.key_distance_m = clamp_or(self.key_distance_m, 2.0, 14.0, DEFAULT_KEY_DISTANCE_M);
        self.fill_intensity = clamp_or(self.fill_intensity, 0.0, 3.0, DEFAULT_FILL_INTENSITY);
        self.fill_azimuth_deg = clamp_or(self.fill_azimuth_deg, -180.0, 180.0, 118.0);
        self.fill_elevation_deg = clamp_or(self.fill_elevation_deg, 2.0, 75.0, 18.0);
        self.ambient_intensity = clamp_or(self.ambient_intensity, 0.0, 1.0, 0.14);
        self.background_intensity = clamp_or(self.background_intensity, 0.2, 2.5, 1.0);
        self.floor_intensity = clamp_or(self.floor_intensity, 0.2, 2.5, 1.0);
    }

    /// 根据人物中心和朝向求本帧灯光架世界参数；heading_yaw 为弧度，方位角字段为度。
    pub fn solve(&self, center: Vec3, heading_yaw: f32) -> LightRig {
        let key_direction = direction_from_spherical(
            heading_yaw + self.key_azimuth_deg.to_radians(),
            self.key_elevation_deg.to_radians(),
        );
        let key_position = center + key_direction * self.key_distance_m;
        let key_target = center;
        let key_forward = (key_target - key_position).normalize_or_zero();
        let key_outer_rad = (self.key_angle_deg * 0.5).to_radians().clamp(0.07, 1.35);
        let key_view = Mat4::look_at_rh(
            key_position,
            key_target,
            if key_forward.y.abs() > 0.995 {
                Vec3::Z
            } else {
                Vec3::Y
            },
        );
        let key_projection = Mat4::perspective_rh(key_outer_rad * 2.0, 1.0, 0.1, 24.0);
        let shadow_bias = Mat4::from_cols_array(&[
            0.5, 0.0, 0.0, 0.0, // 列 0
            0.0, -0.5, 0.0, 0.0, // 列 1：v 翻转
            0.0, 0.0, 1.0, 0.0, 0.5, 0.5, 0.0, 1.0,
        ]);
        let fill_direction = direction_from_spherical(
            heading_yaw + self.fill_azimuth_deg.to_radians(),
            self.fill_elevation_deg.to_radians(),
        );
        let fill_position = center + fill_direction * 4.2;
        LightRig {
            key_enabled: self.key_enabled && self.key_intensity > 0.001,
            key_position,
            key_target,
            key_color_intensity: Vec3::from_array(self.key_color) * self.key_intensity,
            key_inner_cos: (key_outer_rad * 0.72).cos(),
            key_outer_cos: key_outer_rad.cos(),
            key_view_proj: key_projection * key_view,
            key_shadow_matrix: shadow_bias * key_projection * key_view,
            key_range: self.key_distance_m + 8.0,
            fill_enabled: self.fill_enabled && self.fill_intensity > 0.001,
            fill_position,
            fill_color_intensity: Vec3::from_array(self.fill_color) * self.fill_intensity,
            fill_range: 9.0,
            ambient_intensity: self.ambient_intensity,
            background_intensity: self.background_intensity,
            floor_intensity: self.floor_intensity,
            center,
        }
    }
}

/// 求值后的灯光参数（世界空间）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightRig {
    pub key_enabled: bool,
    pub key_position: Vec3,
    pub key_target: Vec3,
    pub key_color_intensity: Vec3,
    /// 内锥余弦（光斑全亮范围）。
    pub key_inner_cos: f32,
    /// 外锥余弦（光斑截止）。
    pub key_outer_cos: f32,
    /// 聚光灯阴影通道裁剪矩阵（光空间 → 裁剪空间）。
    pub key_view_proj: Mat4,
    /// 世界 → 聚光灯阴影贴图 UV/深度矩阵（已含 0.5 偏置与 v 翻转）。
    pub key_shadow_matrix: Mat4,
    pub key_range: f32,
    pub fill_enabled: bool,
    pub fill_position: Vec3,
    pub fill_color_intensity: Vec3,
    pub fill_range: f32,
    pub ambient_intensity: f32,
    pub background_intensity: f32,
    pub floor_intensity: f32,
    pub center: Vec3,
}

/// 方位角（0 = +Z，正值偏向 +X）与俯仰角求单位方向。
pub fn direction_from_spherical(azimuth: f32, elevation: f32) -> Vec3 {
    let cos_elevation = elevation.cos();
    Vec3::new(
        azimuth.sin() * cos_elevation,
        elevation.sin(),
        azimuth.cos() * cos_elevation,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_light_rig_places_key_front_left_and_fill_opposite() {
        let lighting = StageLighting::default();
        let center = Vec3::new(0.0, 1.0, 0.0);
        let rig = lighting.solve(center, 0.0);
        assert!(rig.key_enabled && rig.fill_enabled);
        // 主光在人物前方（+Z）、上方（+Y）、画面左侧（-X）。
        assert!(rig.key_position.z > center.z);
        assert!(rig.key_position.y > center.y);
        assert!(rig.key_position.x < center.x);
        // 补光在相反一侧并偏蓝。
        assert!(rig.fill_position.x > center.x);
        assert!(rig.fill_color_intensity.z > rig.fill_color_intensity.x);
        // 主光到中心的距离与设置一致。
        let distance = (rig.key_position - center).length();
        assert!((distance - lighting.key_distance_m).abs() < 1e-4);
        // 阴影矩阵把主光目标映射到贴图中心附近。
        let clip = rig.key_shadow_matrix * center.extend(1.0);
        assert!(clip.w > 0.0);
        let ndc = clip.truncate() / clip.w;
        assert!((ndc.x - 0.5).abs() < 0.02);
        assert!((ndc.y - 0.5).abs() < 0.02);
        assert!((0.0..=1.0).contains(&ndc.z));
    }

    #[test]
    fn heading_rotates_lights_around_center() {
        let lighting = StageLighting::default();
        let center = Vec3::new(2.0, 1.0, -1.0);
        let rig_front = lighting.solve(center, 0.0);
        let rig_back = lighting.solve(center, std::f32::consts::PI);
        let front_offset = rig_front.key_position - center;
        let back_offset = rig_back.key_position - center;
        assert!((front_offset.x + back_offset.x).abs() < 1e-4);
        assert!((front_offset.z + back_offset.z).abs() < 1e-4);
        assert!((front_offset.y - back_offset.y).abs() < 1e-4);
    }

    #[test]
    fn sanitize_clamps_out_of_range_values() {
        let mut lighting = StageLighting {
            key_intensity: 99.0,
            key_angle_deg: 0.0,
            fill_intensity: f32::NAN,
            ..StageLighting::default()
        };
        lighting.sanitize();
        assert_eq!(lighting.key_intensity, 4.0);
        assert_eq!(lighting.key_angle_deg, 8.0);
        assert_eq!(lighting.fill_intensity, DEFAULT_FILL_INTENSITY);
    }
}
