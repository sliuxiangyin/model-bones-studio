//! 光照路径的 uniform 字节布局：帧（相机、灯光数组、环境参数）与每绘制项。
//!
//! 布局与 `shaders/lit.wgsl`、`shaders/shadow.wgsl`、`shaders/background.wgsl`
//! 里的结构逐字段对应：所有成员都是 4 字节对齐的 vec4 或 mat4x4，
//! 因此按声明顺序写小端 f32 即可与 WGSL 布局一致。

use glam::Mat4;

use crate::{
    asset::{AlphaMode, MaterialData},
    camera::Camera,
    environment::{FrameLighting, LightFrame, LightKind, MAX_LIGHTS as MAX_MANUAL_LIGHTS},
    scene::ShadowBiasMode,
};

/// 着色器一次最多上传的灯数：最多 8 盏手动灯 + 1 盏合成昼夜光（对应 WGSL 的 9 槽数组）。
pub const MAX_UNIFORM_LIGHTS: usize = MAX_MANUAL_LIGHTS + 1;

/// 帧 uniform 字节数：两个矩阵、五个 vec4 与九个灯。
pub const FRAME_UNIFORM_SIZE: u64 = 208 + MAX_UNIFORM_LIGHTS as u64 * 144;

/// 每绘制 uniform 字节数：两个矩阵与六个 vec4。
pub const DRAW_UNIFORM_SIZE: u64 = 224;

/// 阴影通道帧 uniform 字节数：一个矩阵。
pub const SHADOW_FRAME_SIZE: u64 = 64;

/// 一盏灯写入 uniform 的全部数据（含阴影槽位与矩阵）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightUniform {
    pub position: [f32; 3],
    pub range: f32,
    pub direction: [f32; 3],
    pub kind: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    pub cos_inner: f32,
    pub cos_outer: f32,
    /// 阴影槽位；没有阴影时为 -1。
    pub shadow_slot: f32,
    /// 阴影模式码：0 关闭，1 线性偏移，2 旧 v1 NDC 偏移。
    pub shadow_mode: f32,
    pub shadow_matrix: [f32; 16],
    /// 阴影深度偏移：线性模式为深度范围比例，旧模式为 NDC 深度常量。
    pub bias: f32,
    /// 沿几何法线的世界空间偏移，米（两种模式同单位）。
    pub normal_bias: f32,
    /// 阴影投影的线性深度范围（方向光正交、聚光/点光透视共用）。
    pub near: f32,
    pub far: f32,
}

impl LightUniform {
    /// 从求值结果与阴影分配生成；`shadow` 为 `(槽位, 矩阵, 近, 远)`。
    pub fn new(light: &LightFrame, shadow: Option<(u32, Mat4, f32, f32)>) -> Self {
        let (slot, matrix, near, far, shadow_mode) = match shadow {
            Some((slot, matrix, near, far)) => (
                slot as f32,
                matrix.to_cols_array(),
                near,
                far,
                match light.shadow_bias_mode {
                    ShadowBiasMode::Linear => 1.0,
                    ShadowBiasMode::Legacy => 2.0,
                },
            ),
            None => (-1.0, Mat4::IDENTITY.to_cols_array(), 0.0, 0.0, 0.0),
        };
        Self {
            position: light.position,
            range: light.range,
            direction: light.direction,
            kind: match light.kind {
                LightKind::Directional => 0.0,
                LightKind::Point => 1.0,
                LightKind::Spot => 2.0,
            },
            color: light.color,
            intensity: light.intensity,
            cos_inner: light.cos_inner,
            cos_outer: light.cos_outer,
            shadow_slot: slot,
            shadow_mode,
            shadow_matrix: matrix,
            bias: light.shadow_bias,
            normal_bias: light.shadow_normal_bias,
            near,
            far,
        }
    }
}

/// 帧 uniform 的输入。
pub struct FrameInputs<'a> {
    pub camera: &'a Camera,
    pub lighting: &'a FrameLighting,
    pub lights: &'a [LightUniform],
    /// 环境贴图是否已上传。
    pub env_present: bool,
    /// 镜面预滤波 mip 链的最大层级。
    pub specular_max_lod: f32,
}

/// 帧 uniform 字节。
pub fn frame_bytes(inputs: &FrameInputs<'_>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME_UNIFORM_SIZE as usize);
    push_matrix(&mut bytes, inputs.camera.view_projection());
    push_matrix(&mut bytes, inputs.camera.view_projection().inverse());
    push_vec4(
        &mut bytes,
        [
            inputs.camera.position.x,
            inputs.camera.position.y,
            inputs.camera.position.z,
            inputs.lighting.exposure,
        ],
    );
    push_vec4(
        &mut bytes,
        [
            inputs.lighting.background.intensity,
            inputs.lighting.lighting.intensity,
            inputs.lighting.background.rotation_radians,
            inputs.lighting.lighting.rotation_radians,
        ],
    );
    push_vec4(
        &mut bytes,
        [
            f32::from(u8::from(
                inputs.lighting.background.enabled && inputs.env_present,
            )),
            f32::from(u8::from(
                inputs.lighting.lighting.enabled && inputs.env_present,
            )),
            f32::from(u8::from(inputs.env_present)),
            inputs.specular_max_lod,
        ],
    );
    push_vec4(&mut bytes, [inputs.lighting.tonemap.code(), 0.0, 0.0, 0.0]);
    push_vec4(&mut bytes, [inputs.lights.len() as f32, 0.0, 0.0, 0.0]);
    for index in 0..MAX_UNIFORM_LIGHTS {
        match inputs.lights.get(index) {
            Some(light) => push_light(&mut bytes, light),
            None => push_light(&mut bytes, &LightUniform::new(&blank_light(), None)),
        }
    }
    bytes
}

/// 一个全零的灯，占位未使用的数组元素。
fn blank_light() -> LightFrame {
    LightFrame {
        id: String::new(),
        kind: LightKind::Directional,
        color: [0.0; 3],
        intensity: 0.0,
        enabled: false,
        cast_shadow: false,
        position: [0.0; 3],
        direction: [0.0, -1.0, 0.0],
        range: 1.0,
        cos_inner: 1.0,
        cos_outer: 0.0,
        shadow_bias: 0.0,
        shadow_normal_bias: 0.0,
        shadow_bias_mode: ShadowBiasMode::Linear,
    }
}

fn push_light(bytes: &mut Vec<u8>, light: &LightUniform) {
    push_vec4(
        bytes,
        [
            light.position[0],
            light.position[1],
            light.position[2],
            light.range,
        ],
    );
    push_vec4(
        bytes,
        [
            light.direction[0],
            light.direction[1],
            light.direction[2],
            light.kind,
        ],
    );
    push_vec4(
        bytes,
        [
            light.color[0],
            light.color[1],
            light.color[2],
            light.intensity,
        ],
    );
    push_vec4(
        bytes,
        [
            light.cos_inner,
            light.cos_outer,
            light.shadow_slot,
            light.shadow_mode,
        ],
    );
    for value in light.shadow_matrix {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    push_vec4(
        bytes,
        [light.bias, light.normal_bias, light.near, light.far],
    );
}

/// 一个绘制项写入 uniform 所需的数据。
pub struct DrawInputs<'a> {
    pub model: Mat4,
    pub normal_matrix: Mat4,
    pub determinant_sign: f32,
    pub material: &'a MaterialData,
    pub has_tangents: bool,
}

/// 每绘制 uniform 字节。
pub fn draw_bytes(inputs: &DrawInputs<'_>) -> Vec<u8> {
    let material = inputs.material;
    let mut bytes = Vec::with_capacity(DRAW_UNIFORM_SIZE as usize);
    push_matrix(&mut bytes, inputs.model);
    push_matrix(&mut bytes, inputs.normal_matrix);
    push_vec4(&mut bytes, material.base_color_factor);
    push_vec4(
        &mut bytes,
        [
            material.metallic_factor,
            material.roughness_factor,
            material.normal_scale,
            material.occlusion_strength,
        ],
    );
    push_vec4(
        &mut bytes,
        [
            material.emissive_factor[0],
            material.emissive_factor[1],
            material.emissive_factor[2],
            material.alpha_cutoff,
        ],
    );
    push_vec4(
        &mut bytes,
        [
            f32::from(u8::from(material.normal_texture.is_some())),
            f32::from(u8::from(material.metallic_roughness_texture.is_some())),
            f32::from(u8::from(material.occlusion_texture.is_some())),
            f32::from(u8::from(material.emissive_texture.is_some())),
        ],
    );
    push_vec4(
        &mut bytes,
        [
            f32::from(u8::from(inputs.has_tangents)),
            match material.alpha_mode {
                AlphaMode::Opaque => 0.0,
                AlphaMode::Mask => 1.0,
                AlphaMode::Blend => 2.0,
            },
            f32::from(u8::from(material.double_sided)),
            0.0,
        ],
    );
    push_vec4(&mut bytes, [inputs.determinant_sign, 0.0, 0.0, 0.0]);
    bytes
}

fn push_matrix(bytes: &mut Vec<u8>, matrix: Mat4) {
    for value in matrix.to_cols_array() {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

fn push_vec4(bytes: &mut Vec<u8>, values: [f32; 4]) {
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        environment::{EnvLayerFrame, resolve_lighting},
        scene::interpret,
    };
    use glam::Vec3;
    use serde_json::json;

    fn lighting() -> FrameLighting {
        let config = interpret(
            &json!([{"id": "sun", "kind": "directional", "intensity": 2.0}]),
            &json!({"background": {"enabled": true}, "exposure": 1.5, "tonemap": "aces"}),
        );
        resolve_lighting(&config, None)
    }

    fn camera() -> Camera {
        Camera {
            position: Vec3::new(0.0, 1.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y_degrees: 45.0,
            aspect: 16.0 / 9.0,
            near: 0.1,
            far: 100.0,
        }
    }

    #[test]
    fn frame_bytes_match_the_declared_size() {
        let lighting = lighting();
        let uniforms = vec![LightUniform::new(&lighting.lights[0], None)];
        let bytes = frame_bytes(&FrameInputs {
            camera: &camera(),
            lighting: &lighting,
            lights: &uniforms,
            env_present: false,
            specular_max_lod: 4.0,
        });
        assert_eq!(bytes.len() as u64, FRAME_UNIFORM_SIZE);
        assert_eq!(FRAME_UNIFORM_SIZE, 1504);
        assert_eq!(MAX_UNIFORM_LIGHTS, 9);
    }

    #[test]
    fn frame_bytes_upload_all_nine_slots_with_daylight_last() {
        use crate::environment::{LocalTimeSample, resolve_lighting_at};
        let lights: Vec<_> = (0..MAX_MANUAL_LIGHTS)
            .map(|index| {
                json!({
                    "id": format!("lamp-{index}"),
                    "kind": "point",
                    "color": [1.0, 0.8, 0.6],
                    "intensity": 1.0 + index as f32,
                    "position": [index as f32, 2.0, 0.0],
                    "range": 6.0,
                    "cast_shadow": false
                })
            })
            .collect();
        let config = interpret(
            &json!(lights),
            &json!({"daylight": {"enabled": true, "preset": "demo_cycle"}}),
        );
        let sample = LocalTimeSample::parse("06:30").unwrap();
        let lighting = resolve_lighting_at(&config, None, Some(&sample));
        assert_eq!(lighting.lights.len(), 9);
        let uniforms: Vec<LightUniform> = lighting
            .lights
            .iter()
            .map(|light| LightUniform::new(light, None))
            .collect();
        let bytes = frame_bytes(&FrameInputs {
            camera: &camera(),
            lighting: &lighting,
            lights: &uniforms,
            env_present: false,
            specular_max_lod: 4.0,
        });
        assert_eq!(bytes.len() as u64, FRAME_UNIFORM_SIZE);
        let values: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        assert!((values[48] - 9.0).abs() < 1e-6, "counts.x 应为 9 盏");
        // 第 9 个槽位从 52 + 8 * 36 = 340 个 f32 起，颜色强度在槽位内偏移 +8..+11。
        let ninth_start = 52 + 8 * 36;
        assert!(
            (values[ninth_start + 11] - lighting.lights[8].intensity).abs() < 1e-5,
            "第 9 槽应携带合成昼夜光强度"
        );
        assert!(
            (values[ninth_start + 10] - lighting.lights[8].color[2]).abs() < 1e-5,
            "第 9 槽应携带合成昼夜光颜色"
        );
    }

    #[test]
    fn frame_bytes_carry_exposure_tonemap_and_light_count() {
        let lighting = lighting();
        let uniforms = vec![LightUniform::new(&lighting.lights[0], None)];
        let bytes = frame_bytes(&FrameInputs {
            camera: &camera(),
            lighting: &lighting,
            lights: &uniforms,
            env_present: true,
            specular_max_lod: 4.0,
        });
        let values: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        // 偏移 32 个 f32 起是 camera vec4，w 分量是曝光。
        assert!((values[35] - 1.5).abs() < 1e-6);
        // tone.x 是色调映射编号。
        assert!((values[44] - 2.0).abs() < 1e-6);
        // counts.x 是灯数。
        assert!((values[48] - 1.0).abs() < 1e-6);
        // 第一盏灯从偏移 52 起：位置与范围 52..56，方向与类型 56..60，颜色与强度 60..64。
        assert!((values[51] - 0.0).abs() < 1e-6, "counts.w 保留位");
        assert!((values[55] - 10.0).abs() < 1e-6, "默认范围");
        assert!((values[57] - -1.0).abs() < 1e-6, "默认方向");
        assert!((values[59] - 0.0).abs() < 1e-6, "kind 为 0（方向光）");
        assert!((values[63] - 2.0).abs() < 1e-6, "强度");
    }

    #[test]
    fn unused_light_slots_are_blank() {
        let lighting = lighting();
        let bytes = frame_bytes(&FrameInputs {
            camera: &camera(),
            lighting: &lighting,
            lights: &[],
            env_present: false,
            specular_max_lod: 4.0,
        });
        let values: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        assert!((values[48] - 0.0).abs() < 1e-6, "灯数应为 0");
        for value in &values[52..] {
            assert!(value.is_finite());
        }
    }

    #[test]
    fn draw_bytes_match_the_declared_size_and_carry_alpha_mode() {
        let material = MaterialData {
            roughness_factor: 0.25,
            alpha_mode: AlphaMode::Mask,
            alpha_cutoff: 0.4,
            double_sided: true,
            normal_texture: Some(0),
            ..MaterialData::default()
        };
        let bytes = draw_bytes(&DrawInputs {
            model: Mat4::IDENTITY,
            normal_matrix: Mat4::IDENTITY,
            determinant_sign: -1.0,
            material: &material,
            has_tangents: true,
        });
        assert_eq!(bytes.len() as u64, DRAW_UNIFORM_SIZE);
        let values: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        // 两个矩阵占 0..32；随后依次是基础色 32..36、pbr 36..40、自发光与阈值 40..44、
        // 贴图标志 44..48、模式标志 48..52、镜像符号 52..56。
        assert!((values[37] - 0.25).abs() < 1e-6, "粗糙度");
        assert!((values[43] - 0.4).abs() < 1e-6, "alpha 阈值");
        assert!((values[44] - 1.0).abs() < 1e-6, "有法线贴图");
        assert!((values[48] - 1.0).abs() < 1e-6, "有顶点切线");
        assert!((values[49] - 1.0).abs() < 1e-6, "镂空模式");
        assert!((values[50] - 1.0).abs() < 1e-6, "双面");
        assert!((values[52] - -1.0).abs() < 1e-6, "镜像符号");
    }

    #[test]
    fn shadow_mode_carries_linear_and_legacy_settings() {
        let linear = interpret(&json!([{"id": "sun", "kind": "directional"}]), &json!({}));
        let linear_lighting = resolve_lighting(&linear, None);
        let linear_light = &linear_lighting.lights[0];
        let linear_uniform = LightUniform::new(linear_light, Some((0, Mat4::IDENTITY, 0.5, 10.0)));
        assert_eq!(linear_uniform.shadow_mode, 1.0);
        assert_eq!(LightUniform::new(linear_light, None).shadow_mode, 0.0);

        let legacy = interpret(
            &json!([{"id": "sun", "kind": "directional", "shadow_bias": 0.0}]),
            &json!({}),
        );
        let legacy_lighting = resolve_lighting(&legacy, None);
        let legacy_uniform = LightUniform::new(
            &legacy_lighting.lights[0],
            Some((0, Mat4::IDENTITY, 0.5, 10.0)),
        );
        assert_eq!(legacy_uniform.shadow_mode, 2.0);
    }

    #[test]
    fn env_layer_frames_are_finite() {
        let layer = EnvLayerFrame {
            enabled: true,
            intensity: 2.0,
            rotation_radians: 0.5,
        };
        assert!(layer.intensity.is_finite() && layer.rotation_radians.is_finite());
    }
}
