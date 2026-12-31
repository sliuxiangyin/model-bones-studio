//! 环境层：HDRI 解码、图像照明预计算与每帧灯光求值。
//!
//! 本模块只做纯计算，不持有 GPU 句柄、不写盘。渲染层按 `FrameLighting` 申请
//! 阴影贴图、环境纹理与着色参数；旋转、曝光与色调映射都在着色器里按这些参数求值。

mod daylight;
mod hdr;
mod host_clock;
mod ibl;

use std::sync::Arc;

pub use daylight::{DaylightEval, LocalTimeSample};
pub use hdr::{HdrImage, decode_hdr, load_hdr};
pub use host_clock::host_local_time;
pub use ibl::{IRRADIANCE_HEIGHT, IRRADIANCE_WIDTH, IblMaps, SPECULAR_LEVELS, build_ibl};

use crate::scene::{EnvLayer, EnvironmentDesc, LightDesc, LightingConfig, ShadowBiasMode, Tonemap};

/// 灯型在环境层的再导出：每帧灯光参数按它分支。
pub use crate::scene::LightKind;

/// 一盏灯的求值结果：方向已归一化、锥角已转成余弦。
#[derive(Debug, Clone, PartialEq)]
pub struct LightFrame {
    pub id: String,
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub enabled: bool,
    pub cast_shadow: bool,
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub range: f32,
    pub cos_inner: f32,
    pub cos_outer: f32,
    pub shadow_bias: f32,
    pub shadow_normal_bias: f32,
    pub shadow_bias_mode: ShadowBiasMode,
}

impl LightFrame {
    /// 从作者描述求值。
    pub fn from_desc(desc: &LightDesc) -> Self {
        Self {
            id: desc.id.clone(),
            kind: desc.kind,
            color: desc.color,
            intensity: desc.intensity,
            enabled: desc.enabled,
            cast_shadow: desc.cast_shadow,
            position: desc.position,
            direction: desc.normalized_direction(),
            range: desc.range,
            cos_inner: desc.inner_angle_deg.to_radians().cos(),
            cos_outer: desc.outer_angle_deg.to_radians().cos(),
            shadow_bias: desc.shadow_bias,
            shadow_normal_bias: desc.shadow_normal_bias,
            shadow_bias_mode: desc.shadow_bias_mode,
        }
    }
}

/// 环境一层的求值结果：旋转角已转成弧度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvLayerFrame {
    pub enabled: bool,
    pub intensity: f32,
    pub rotation_radians: f32,
}

impl EnvLayerFrame {
    fn from_desc(layer: EnvLayer) -> Self {
        Self {
            enabled: layer.enabled,
            intensity: layer.intensity,
            rotation_radians: layer.rotation_deg.to_radians(),
        }
    }
}

/// 一帧的灯光与环境参数。
#[derive(Debug, Clone, PartialEq)]
pub struct FrameLighting {
    pub lights: Vec<LightFrame>,
    pub background: EnvLayerFrame,
    pub lighting: EnvLayerFrame,
    pub exposure: f32,
    pub tonemap: Tonemap,
    /// 已解码的环境图；背景或照明启用时才需要。
    pub image: Option<Arc<HdrImage>>,
    /// 自动昼夜求值结果；未启用或尚无宿主时间样本时为 None。
    pub daylight: Option<DaylightEval>,
    /// 手动灯一次最多参与照明的数量；合成昼夜光另占渲染层的保留槽位，不计入此上限。
    pub max_lights: usize,
}

impl FrameLighting {
    /// 作者手动灯（不含合成昼夜光）。`resolve_lighting_at` 追加合成光时它在末尾。
    pub fn manual_lights(&self) -> &[LightFrame] {
        if self.daylight.is_some() {
            let end = self.lights.len().saturating_sub(1);
            &self.lights[..end]
        } else {
            &self.lights
        }
    }

    /// 合成昼夜光；未启用或没有时间样本时为 None。
    pub fn daylight_light(&self) -> Option<&LightFrame> {
        self.daylight.as_ref()?;
        self.lights.last()
    }
}

/// 一次最多参与照明的手动灯数（旧场景截断上限）；合成昼夜光另占渲染层一个槽位。
pub const MAX_LIGHTS: usize = 8;

/// 由作者配置与已解码环境图求出一帧的灯光参数（不带时间样本，保持旧场景语义）。
///
/// 不返回错误：环境图缺失时背景与照明自动失效，由调用方在报告里说明。
pub fn resolve_lighting(config: &LightingConfig, image: Option<Arc<HdrImage>>) -> FrameLighting {
    resolve_lighting_at(config, image, None)
}

/// 由作者配置、环境图与可选本地时间样本求出一帧的灯光参数。
///
/// 手动灯始终按作者配置原样输出；仅当 `daylight.enabled` 为真且给出时间样本时，
/// 才在手动灯之后追加一盏不投影的合成方向光。手动灯仍按 [`MAX_LIGHTS`] 截断多余项，
/// 合成光使用渲染层独立保留的槽位，不替换也不挤占最多 8 盏手动灯。
pub fn resolve_lighting_at(
    config: &LightingConfig,
    image: Option<Arc<HdrImage>>,
    time: Option<&LocalTimeSample>,
) -> FrameLighting {
    let environment = config.environment.clone().unwrap_or_default();
    let image = image.filter(|_| environment.background.enabled || environment.lighting.enabled);
    let mut lights: Vec<LightFrame> = config.lights.iter().map(LightFrame::from_desc).collect();
    let mut daylight = None;
    if let Some(desc) = environment.daylight
        && desc.enabled
        && let Some(sample) = time
    {
        let eval = DaylightEval::evaluate(desc.preset, sample);
        lights.push(daylight_light_frame(&eval));
        daylight = Some(eval);
    }
    FrameLighting {
        lights,
        background: EnvLayerFrame::from_desc(environment.background),
        lighting: EnvLayerFrame::from_desc(environment.lighting),
        exposure: environment.exposure,
        tonemap: environment.tonemap,
        daylight,
        image,
        max_lights: MAX_LIGHTS,
    }
}

/// 自动昼夜合成光：不写回作者灯光表，不投实时阴影，ID 固定为 `daylight`。
fn daylight_light_frame(eval: &DaylightEval) -> LightFrame {
    LightFrame {
        id: "daylight".to_string(),
        kind: LightKind::Directional,
        color: eval.color,
        intensity: eval.intensity,
        enabled: true,
        cast_shadow: false,
        position: [0.0, 10.0, 0.0],
        direction: eval.direction,
        range: 10.0,
        cos_inner: 20.0f32.to_radians().cos(),
        cos_outer: 35.0f32.to_radians().cos(),
        shadow_bias: 0.0001,
        shadow_normal_bias: 0.001,
        shadow_bias_mode: ShadowBiasMode::Linear,
    }
}

/// 背景或照明是否真的生效（启用且有环境图）。
pub fn environment_active(frame: &FrameLighting) -> bool {
    frame.image.is_some() && (frame.background.enabled || frame.lighting.enabled)
}

/// 供报告使用：环境对象里配置的 HDRI 路径是否被真正加载。
pub fn environment_needs_image(environment: &EnvironmentDesc) -> bool {
    environment.background.enabled || environment.lighting.enabled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::interpret;
    use serde_json::json;

    fn sample() -> HdrImage {
        HdrImage {
            width: 16,
            height: 8,
            rgb: vec![1.0; 16 * 8 * 3],
        }
    }

    #[test]
    fn resolve_normalizes_direction_and_cone_cosines() {
        let config = interpret(
            &json!([{
                "id": "spot",
                "kind": "spot",
                "direction": [0.0, -2.0, 0.0],
                "inner_angle_deg": 0.0,
                "outer_angle_deg": 60.0
            }]),
            &json!({}),
        );
        let frame = resolve_lighting(&config, None);
        assert_eq!(frame.lights.len(), 1);
        assert_eq!(frame.lights[0].direction, [0.0, -1.0, 0.0]);
        assert!((frame.lights[0].cos_inner - 1.0).abs() < 1e-6);
        assert!((frame.lights[0].cos_outer - 0.5).abs() < 1e-6);
        assert!(frame.image.is_none());
    }

    #[test]
    fn environment_image_is_dropped_when_nothing_is_enabled() {
        let config = interpret(&json!([]), &json!({"hdri": "env/a.hdr"}));
        let frame = resolve_lighting(&config, Some(Arc::new(sample())));
        assert!(frame.image.is_none());
        assert!(!environment_active(&frame));
    }

    #[test]
    fn background_only_keeps_the_image_and_keeps_layers_independent() {
        let config = interpret(
            &json!([]),
            &json!({
                "hdri": "env/a.hdr",
                "background": {"enabled": true, "rotation_deg": 90.0},
                "lighting": {"enabled": false}
            }),
        );
        let frame = resolve_lighting(&config, Some(Arc::new(sample())));
        assert!(frame.image.is_some());
        assert!(frame.background.enabled);
        assert!(!frame.lighting.enabled);
        assert!((frame.background.rotation_radians - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert!(environment_active(&frame));
    }

    #[test]
    fn uninterpreted_environment_falls_back_to_defaults() {
        let config = interpret(&json!([]), &json!({"sky": "dusk"}));
        let frame = resolve_lighting(&config, Some(Arc::new(sample())));
        assert!(frame.image.is_none());
        assert_eq!(frame.exposure, 1.0);
        assert_eq!(frame.tonemap, Tonemap::None);
    }

    #[test]
    fn needs_image_follows_the_layers() {
        let mut environment = EnvironmentDesc::default();
        assert!(!environment_needs_image(&environment));
        environment.lighting.enabled = true;
        assert!(environment_needs_image(&environment));
    }

    #[test]
    fn daylight_appends_a_synthetic_light_after_manual_lights() {
        let config = interpret(
            &json!([{
                "id": "lamp",
                "kind": "point",
                "color": [1.0, 0.8, 0.6],
                "intensity": 12.0,
                "position": [1.0, 2.0, 3.0],
                "cast_shadow": true
            }]),
            &json!({"daylight": {"enabled": true, "preset": "demo_cycle"}}),
        );
        assert!(config.is_lit());
        let sample = LocalTimeSample::parse("12:00").unwrap();
        let base = resolve_lighting(&config, None);
        assert_eq!(base.lights.len(), 1, "不带时间样本时不应追加合成光");
        assert!(base.daylight.is_none());
        let frame = resolve_lighting_at(&config, None, Some(&sample));
        assert_eq!(frame.lights.len(), 2);
        assert_eq!(frame.lights[0], base.lights[0], "手动灯必须原样保留");
        let synthetic = &frame.lights[1];
        assert_eq!(synthetic.id, "daylight");
        assert_eq!(synthetic.kind, LightKind::Directional);
        assert!(synthetic.enabled);
        assert!(!synthetic.cast_shadow);
        let eval = frame.daylight.as_ref().expect("应附带昼夜求值");
        assert_eq!(eval.time, sample);
        assert_eq!(synthetic.color, eval.color);
        assert!((synthetic.intensity - eval.intensity).abs() < 1e-6);
        assert_eq!(synthetic.direction, eval.direction);
        assert_eq!(eval.preset, crate::scene::DaylightPreset::DemoCycle);
    }

    #[test]
    fn daylight_disabled_or_without_sample_matches_legacy_resolution() {
        let disabled = interpret(
            &json!([{"id": "sun", "kind": "directional", "intensity": 2.0}]),
            &json!({"daylight": {"enabled": false, "preset": "demo_cycle"}}),
        );
        let sample = LocalTimeSample::parse("06:30").unwrap();
        let legacy = resolve_lighting(&disabled, None);
        let with_time = resolve_lighting_at(&disabled, None, Some(&sample));
        assert_eq!(with_time, legacy);
        assert!(with_time.daylight.is_none());
        assert_eq!(with_time.lights.len(), 1);

        let enabled = interpret(
            &json!([]),
            &json!({"daylight": {"enabled": true, "preset": "demo_cycle"}}),
        );
        let no_sample = resolve_lighting_at(&enabled, None, None);
        assert!(no_sample.daylight.is_none());
        assert!(no_sample.lights.is_empty());
        assert!(no_sample.lights.len() <= MAX_LIGHTS);
    }

    #[test]
    fn synthetic_daylight_is_appended_last_when_manual_lights_fill_the_limit() {
        let lights: Vec<_> = (0..MAX_LIGHTS)
            .map(|index| {
                json!({
                    "id": format!("lamp-{index}"),
                    "kind": "point",
                    "intensity": 1.0,
                    "position": [index as f32, 1.0, 0.0]
                })
            })
            .collect();
        let config = interpret(
            &json!(lights),
            &json!({"daylight": {"enabled": true, "preset": "demo_cycle"}}),
        );
        let sample = LocalTimeSample::parse("12:00").unwrap();
        let frame = resolve_lighting_at(&config, None, Some(&sample));
        assert_eq!(frame.lights.len(), MAX_LIGHTS + 1);
        for (index, light) in frame.lights[..MAX_LIGHTS].iter().enumerate() {
            assert_eq!(light.id, format!("lamp-{index}"));
        }
        assert_eq!(frame.lights[MAX_LIGHTS].id, "daylight");
        assert_eq!(frame.manual_lights().len(), MAX_LIGHTS);
        assert_eq!(frame.daylight_light().unwrap().id, "daylight");
        assert_eq!(
            frame.manual_lights(),
            &frame.lights[..MAX_LIGHTS],
            "合成光不得占用或替换手动灯"
        );
    }
}
