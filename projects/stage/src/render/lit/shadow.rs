//! 阴影：方向光与聚光用正交/透视阴影贴图，点光用六面深度数组。
//!
//! 支持范围（写进交付报告并在渲染报告里计数）：
//!
//! - 方向光与聚光共用 `SHADOW_MAP_SLOTS` 张阴影贴图；
//! - 点光最多 `POINT_SHADOW_SLOTS` 盏，每盏六个面；
//! - 超出槽位的灯不投射阴影，仍参与照明；
//! - 方向光的阴影范围按场景包围球取，场景外的物体不投影；
//! - 点光与聚光的近裁剪面固定为 `POINT_NEAR`，更近的表面不投影。

use glam::{Mat4, Vec3, Vec4};

use crate::{
    environment::{LightFrame, LightKind},
    scene::Aabb,
};

use super::super::{device::GpuContext, pipeline::DEPTH_FORMAT};

/// 方向光与聚光的阴影贴图槽位数。
pub const SHADOW_MAP_SLOTS: u32 = 4;
/// 点光阴影槽位数（每盏六个面）。
pub const POINT_SHADOW_SLOTS: u32 = 2;
/// 方向光与聚光阴影贴图的边长。
pub const SHADOW_MAP_SIZE: u32 = 1024;
/// 点光阴影每个面的边长。
pub const POINT_SHADOW_SIZE: u32 = 512;
/// 点光与聚光的近裁剪面，米。
pub const POINT_NEAR: f32 = 0.05;

/// 一盏灯分到的阴影资源。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShadowSlot {
    /// 方向光或聚光：阴影贴图层号、「世界 → 阴影 UV」矩阵与线性深度范围。
    Map {
        layer: u32,
        matrix: Mat4,
        near: f32,
        far: f32,
    },
    /// 点光：起始层号（占六层）与近远裁剪面。
    Point {
        base_layer: u32,
        near: f32,
        far: f32,
    },
}

/// 一次阴影通道：渲染目标层与该层的视图投影矩阵。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowPass {
    pub point: bool,
    pub layer: u32,
    pub view_proj: Mat4,
}

/// 全部灯的阴影分配结果。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShadowPlan {
    /// 与参与照明的灯下标一一对应；没有分到槽位时为 `None`。
    pub slots: Vec<Option<ShadowSlot>>,
    pub passes: Vec<ShadowPass>,
    /// 想要阴影但没有分到槽位的灯数。
    pub dropped: usize,
}

/// 按灯型分配槽位并算出各通道矩阵。
pub fn plan_shadows(lights: &[LightFrame], bounds: &Aabb) -> ShadowPlan {
    let mut plan = ShadowPlan {
        slots: vec![None; lights.len()],
        ..ShadowPlan::default()
    };
    let mut map_slots = 0u32;
    let mut point_slots = 0u32;
    for (index, light) in lights.iter().enumerate() {
        if !light.enabled || !light.cast_shadow {
            continue;
        }
        match light.kind {
            LightKind::Directional | LightKind::Spot => {
                if map_slots >= SHADOW_MAP_SLOTS {
                    plan.dropped += 1;
                    continue;
                }
                let layer = map_slots;
                map_slots += 1;
                let (view_proj, near, far) = match light.kind {
                    LightKind::Directional => {
                        let radius = directional_radius(bounds);
                        (
                            directional_view_proj(light, bounds),
                            radius * 0.5,
                            radius * 3.5,
                        )
                    }
                    _ => (
                        spot_view_proj(light),
                        POINT_NEAR,
                        light.range.max(POINT_NEAR + 0.01),
                    ),
                };
                plan.slots[index] = Some(ShadowSlot::Map {
                    layer,
                    matrix: bias_matrix() * view_proj,
                    near,
                    far,
                });
                plan.passes.push(ShadowPass {
                    point: false,
                    layer,
                    view_proj,
                });
            }
            LightKind::Point => {
                if point_slots >= POINT_SHADOW_SLOTS {
                    plan.dropped += 1;
                    continue;
                }
                let base_layer = point_slots * 6;
                point_slots += 1;
                plan.slots[index] = Some(ShadowSlot::Point {
                    base_layer,
                    near: POINT_NEAR,
                    far: light.range,
                });
                for face in 0..6u32 {
                    plan.passes.push(ShadowPass {
                        point: true,
                        layer: base_layer + face,
                        view_proj: point_face_view_proj(light, face),
                    });
                }
            }
        }
    }
    plan
}

/// 把裁剪坐标映射到阴影贴图坐标：u = x/2+1/2，v = -y/2+1/2，深度保持 0..1。
fn bias_matrix() -> Mat4 {
    Mat4::from_cols(
        Vec4::new(0.5, 0.0, 0.0, 0.0),
        Vec4::new(0.0, -0.5, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 1.0, 0.0),
        Vec4::new(0.5, 0.5, 0.0, 1.0),
    )
}

fn up_for(direction: Vec3) -> Vec3 {
    if direction.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    }
}

fn directional_radius(bounds: &Aabb) -> f32 {
    if bounds.is_empty() {
        1.0
    } else {
        bounds.radius().max(0.5)
    }
}

fn directional_view_proj(light: &LightFrame, bounds: &Aabb) -> Mat4 {
    let center = if bounds.is_empty() {
        Vec3::ZERO
    } else {
        bounds.center()
    };
    let radius = directional_radius(bounds);
    let direction = Vec3::from_array(light.direction);
    let eye = center - direction * radius * 2.0;
    let view = Mat4::look_at_rh(eye, center, up_for(direction));
    let projection =
        Mat4::orthographic_rh(-radius, radius, -radius, radius, radius * 0.5, radius * 3.5);
    projection * view
}

fn spot_view_proj(light: &LightFrame) -> Mat4 {
    let position = Vec3::from_array(light.position);
    let direction = Vec3::from_array(light.direction);
    let outer = light.cos_outer.acos();
    let fov = (outer * 2.0).clamp(0.05, 179.0_f32.to_radians());
    let view = Mat4::look_at_rh(position, position + direction, up_for(direction));
    let projection = Mat4::perspective_rh(fov, 1.0, POINT_NEAR, light.range.max(POINT_NEAR + 0.01));
    projection * view
}

/// 点光六个面的前向与上方向，与着色器里的 `face_basis` / `face_up` 一致。
pub fn point_face_basis(face: u32) -> (Vec3, Vec3) {
    let forward = match face {
        0 => Vec3::X,
        1 => Vec3::NEG_X,
        2 => Vec3::Y,
        3 => Vec3::NEG_Y,
        4 => Vec3::Z,
        _ => Vec3::NEG_Z,
    };
    let up = if face == 2 || face == 3 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    (forward, up)
}

fn point_face_view_proj(light: &LightFrame, face: u32) -> Mat4 {
    let position = Vec3::from_array(light.position);
    let (forward, up) = point_face_basis(face);
    let view = Mat4::look_at_rh(position, position + forward, up);
    let projection = Mat4::perspective_rh(
        std::f32::consts::FRAC_PI_2,
        1.0,
        POINT_NEAR,
        light.range.max(POINT_NEAR + 0.01),
    );
    projection * view
}

/// 方向光/聚光阴影贴图与点光六面深度数组。
pub struct ShadowTextures {
    pub maps: wgpu::Texture,
    pub maps_view: wgpu::TextureView,
    pub point: wgpu::Texture,
    pub point_view: wgpu::TextureView,
}

impl ShadowTextures {
    /// 建两张深度数组纹理，并各取一个整组视图供着色器采样。
    pub fn new(context: &GpuContext) -> Self {
        let maps = depth_array(
            context,
            "stage-shadow-maps",
            SHADOW_MAP_SIZE,
            SHADOW_MAP_SLOTS,
        );
        let point = depth_array(
            context,
            "stage-point-shadow-maps",
            POINT_SHADOW_SIZE,
            POINT_SHADOW_SLOTS * 6,
        );
        let array_view = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..wgpu::TextureViewDescriptor::default()
            })
        };
        Self {
            maps_view: array_view(&maps),
            point_view: array_view(&point),
            maps,
            point,
        }
    }

    /// 阴影通道写入的单层视图。
    pub fn layer_view(&self, point: bool, layer: u32) -> wgpu::TextureView {
        let texture = if point { &self.point } else { &self.maps };
        texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("stage-shadow-layer"),
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: layer,
            array_layer_count: Some(1),
            ..wgpu::TextureViewDescriptor::default()
        })
    }
}

fn depth_array(context: &GpuContext, label: &str, size: u32, layers: u32) -> wgpu::Texture {
    context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(kind: LightKind, cast_shadow: bool) -> LightFrame {
        LightFrame {
            id: format!("{kind:?}"),
            kind,
            color: [1.0; 3],
            intensity: 1.0,
            enabled: true,
            cast_shadow,
            position: [0.0, 2.0, 0.0],
            direction: [0.0, -1.0, 0.0],
            range: 10.0,
            cos_inner: 0.9,
            cos_outer: 0.7,
            shadow_bias: 0.0001,
            shadow_normal_bias: 0.001,
            shadow_bias_mode: crate::scene::ShadowBiasMode::Linear,
        }
    }

    fn bounds() -> Aabb {
        Aabb {
            min: Vec3::new(-2.0, 0.0, -2.0),
            max: Vec3::new(2.0, 2.0, 2.0),
        }
    }

    #[test]
    fn disabled_lights_and_non_casting_lights_get_no_slot() {
        let mut disabled = light(LightKind::Directional, true);
        disabled.enabled = false;
        let plan = plan_shadows(&[disabled, light(LightKind::Point, false)], &bounds());
        assert!(plan.slots.iter().all(Option::is_none));
        assert!(plan.passes.is_empty());
        assert_eq!(plan.dropped, 0);
    }

    #[test]
    fn each_light_type_uses_its_own_slots() {
        let plan = plan_shadows(
            &[
                light(LightKind::Directional, true),
                light(LightKind::Spot, true),
                light(LightKind::Point, true),
            ],
            &bounds(),
        );
        assert!(matches!(
            plan.slots[0],
            Some(ShadowSlot::Map { layer: 0, .. })
        ));
        assert!(matches!(
            plan.slots[1],
            Some(ShadowSlot::Map { layer: 1, .. })
        ));
        assert!(matches!(
            plan.slots[2],
            Some(ShadowSlot::Point { base_layer: 0, .. })
        ));
        // 方向光与聚光各一个通道，点光六个面。
        assert_eq!(plan.passes.len(), 8);
        assert_eq!(plan.passes.iter().filter(|pass| pass.point).count(), 6);
    }

    #[test]
    fn slots_are_capped_and_extra_lights_are_counted() {
        let lights: Vec<LightFrame> = (0..7)
            .map(|_| light(LightKind::Directional, true))
            .collect();
        let plan = plan_shadows(&lights, &bounds());
        assert_eq!(
            plan.slots.iter().flatten().count(),
            SHADOW_MAP_SLOTS as usize
        );
        assert_eq!(plan.dropped, 3);

        let points: Vec<LightFrame> = (0..4).map(|_| light(LightKind::Point, true)).collect();
        let plan = plan_shadows(&points, &bounds());
        assert_eq!(
            plan.slots.iter().flatten().count(),
            POINT_SHADOW_SLOTS as usize
        );
        assert_eq!(plan.dropped, 2);
        assert_eq!(plan.passes.len(), POINT_SHADOW_SLOTS as usize * 6);
    }

    #[test]
    fn map_slots_record_linear_depth_bounds() {
        let plan = plan_shadows(
            &[
                light(LightKind::Directional, true),
                light(LightKind::Spot, true),
            ],
            &bounds(),
        );
        let radius = bounds().radius().max(0.5);
        let Some(ShadowSlot::Map { near, far, .. }) = plan.slots[0] else {
            panic!("方向光应分到阴影贴图");
        };
        assert!((near - radius * 0.5).abs() < 1e-5);
        assert!((far - radius * 3.5).abs() < 1e-5);
        let Some(ShadowSlot::Map { near, far, .. }) = plan.slots[1] else {
            panic!("聚光应分到阴影贴图");
        };
        assert_eq!(near, POINT_NEAR);
        assert!((far - 10.0).abs() < 1e-6);
    }

    #[test]
    fn directional_matrix_maps_the_scene_center_into_the_middle() {
        let plan = plan_shadows(&[light(LightKind::Directional, true)], &bounds());
        let Some(ShadowSlot::Map { matrix, .. }) = plan.slots[0] else {
            panic!("方向光应分到阴影贴图");
        };
        let center = bounds().center().extend(1.0);
        let projected = matrix * center;
        let uvw = projected.truncate() / projected.w;
        assert!((uvw.x - 0.5).abs() < 1e-4, "{uvw:?}");
        assert!((uvw.y - 0.5).abs() < 1e-4, "{uvw:?}");
        assert!(uvw.z > 0.0 && uvw.z < 1.0, "{uvw:?}");
    }

    #[test]
    fn point_face_matrices_look_along_their_axes() {
        for face in 0..6u32 {
            let (forward, up) = point_face_basis(face);
            let view_proj = point_face_view_proj(&light(LightKind::Point, true), face);
            let position = Vec3::new(0.0, 2.0, 0.0);
            let target = position + forward;
            let projected = view_proj * target.extend(1.0);
            let ndc = projected.truncate() / projected.w;
            assert!(
                ndc.x.abs() < 1e-3 && ndc.y.abs() < 1e-3,
                "面 {face} 中心 {ndc:?}"
            );
            assert!(ndc.z > 0.0 && ndc.z < 1.0);
            // 面的上方向对应裁剪 +Y。
            let above = view_proj * (target + up * 0.1).extend(1.0);
            let above_ndc = above.truncate() / above.w;
            assert!(
                above_ndc.y > 0.0,
                "面 {face} 的上方向应为 +Y：{above_ndc:?}"
            );
        }
    }

    #[test]
    fn spot_matrix_covers_the_cone() {
        let plan = plan_shadows(&[light(LightKind::Spot, true)], &bounds());
        let Some(ShadowSlot::Map { matrix, .. }) = plan.slots[0] else {
            panic!("聚光应分到阴影贴图");
        };
        let position = Vec3::new(0.0, 2.0, 0.0);
        let projected = matrix * (position + Vec3::new(0.0, -1.0, 0.0)).extend(1.0);
        let uvw = projected.truncate() / projected.w;
        assert!(
            (uvw.x - 0.5).abs() < 1e-3 && (uvw.y - 0.5).abs() < 1e-3,
            "{uvw:?}"
        );
        assert!(uvw.z > 0.0 && uvw.z < 1.0);
    }
}
