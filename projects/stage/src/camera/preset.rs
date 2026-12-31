//! 机位作者描述与校验：位置、目标、朝向、垂直 FOV、裁剪范围、画幅、观察模式与目标引用。
//!
//! 新字段全部可选：旧版只有 id/position/target/fov_y 的条目继续有效（缺失 mode 视为 free、
//! 缺失 aspect 跟随窗口、缺失 near/far 沿用自动裁剪范围），未知额外字段在编辑时原样保留。

use std::fmt;

use anyhow::{Result, anyhow, bail, ensure};
use glam::Quat;
use serde_json::{Map, Value};

/// 输出画幅：与窗口比例分离的固定横向或纵向画幅。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputAspect {
    Landscape16x9,
    Portrait9x16,
}

impl OutputAspect {
    pub const ALL: [Self; 2] = [Self::Landscape16x9, Self::Portrait9x16];

    /// 画幅宽高比。
    pub const fn ratio(self) -> f32 {
        match self {
            Self::Landscape16x9 => 16.0 / 9.0,
            Self::Portrait9x16 => 9.0 / 16.0,
        }
    }

    /// 精确的整数比例（宽, 高），用于构造不拉伸的整数像素内框。
    pub const fn ratio_parts(self) -> (u32, u32) {
        match self {
            Self::Landscape16x9 => (16, 9),
            Self::Portrait9x16 => (9, 16),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Landscape16x9 => "16:9",
            Self::Portrait9x16 => "9:16",
        }
    }

    pub fn parse_str(text: &str) -> Option<Self> {
        match text {
            "16:9" => Some(Self::Landscape16x9),
            "9:16" => Some(Self::Portrait9x16),
            _ => None,
        }
    }
}

impl fmt::Display for OutputAspect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 观察模式：自由飞行、轨道、固定与目标观察。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    Free,
    Orbit,
    Fixed,
    Target,
}

impl CameraMode {
    pub const ALL: [Self; 4] = [Self::Free, Self::Orbit, Self::Fixed, Self::Target];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Orbit => "orbit",
            Self::Fixed => "fixed",
            Self::Target => "target",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Free => "自由飞行",
            Self::Orbit => "轨道",
            Self::Fixed => "固定机位",
            Self::Target => "目标观察",
        }
    }

    pub fn parse_str(text: &str) -> Option<Self> {
        match text {
            "free" => Some(Self::Free),
            "orbit" => Some(Self::Orbit),
            "fixed" => Some(Self::Fixed),
            "target" => Some(Self::Target),
            _ => None,
        }
    }
}

/// 一个已校验的机位条目。
#[derive(Debug, Clone, PartialEq)]
pub struct CameraPreset {
    pub id: String,
    pub position: [f32; 3],
    pub target: [f32; 3],
    /// 朝向四元数 [x, y, z, w]；缺失时按 position/target 与默认上方向推导。
    pub rotation: Option<[f32; 4]>,
    pub fov_y: f32,
    /// 裁剪范围成对出现；旧版缺失表示按场景自动计算。
    pub near: Option<f32>,
    pub far: Option<f32>,
    /// 输出画幅；缺失表示跟随窗口比例（兼容旧场景）。
    pub aspect: Option<OutputAspect>,
    /// 观察模式；旧条目缺失 mode 解析为 free，保持既有自由镜头行为。
    pub mode: CameraMode,
    pub target_object: Option<String>,
    pub transition_secs: Option<f32>,
}

impl CameraPreset {
    /// 归一化后的朝向四元数；未提供 rotation 时返回 None。
    pub fn rotation_quat(&self) -> Option<Quat> {
        let raw = self.rotation?;
        let quat = Quat::from_xyzw(raw[0], raw[1], raw[2], raw[3]);
        let length = quat.length();
        if length.is_finite() && length > 1e-6 {
            Some(quat / length)
        } else {
            None
        }
    }
}

/// 一次解释得到的机位配置：条目按作者顺序保留，默认机位为 ID 引用。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraConfig {
    pub presets: Vec<CameraPreset>,
    pub default_camera: Option<String>,
}

impl CameraConfig {
    pub fn get(&self, id: &str) -> Option<&CameraPreset> {
        self.presets.iter().find(|preset| preset.id == id)
    }

    pub fn default_preset(&self) -> Option<&CameraPreset> {
        let id = self.default_camera.as_deref()?;
        self.get(id)
    }
}

/// 解析并校验全部机位条目、唯一 ID 与 default_camera 引用闭合。
pub fn interpret_cameras(cameras: &Value, default_camera: &Value) -> Result<CameraConfig> {
    let entries = cameras
        .as_array()
        .ok_or_else(|| anyhow!("场景字段 cameras 必须是数组"))?;
    let mut presets = Vec::with_capacity(entries.len());
    let mut ids = std::collections::BTreeSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let object = entry
            .as_object()
            .ok_or_else(|| anyhow!("场景字段 cameras 第 {} 项必须是对象", index + 1))?;
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| anyhow!("场景字段 cameras 第 {} 项缺少有效 id", index + 1))?;
        ensure!(!ids.contains(id), "场景字段 cameras 的机位 ID 重复：{id}");
        ids.insert(id.to_string());
        presets.push(parse_camera_fields(object, id)?);
    }
    let default_camera = match default_camera {
        Value::Null => None,
        Value::String(name) => {
            ensure!(
                !name.trim().is_empty(),
                "默认机位 default_camera 不能为空字符串"
            );
            ensure!(
                ids.contains(name),
                "默认机位 default_camera 引用了不存在的机位：{name}"
            );
            Some(name.clone())
        }
        _ => bail!("场景字段 default_camera（默认机位）必须是 null 或字符串"),
    };
    Ok(CameraConfig {
        presets,
        default_camera,
    })
}

/// 校验单个机位条目的字段（用于编辑命令里直接构造的预设）。
pub fn validate_camera_preset(preset: &CameraPreset) -> Result<()> {
    ensure!(!preset.id.trim().is_empty(), "机位 ID 不能为空字符串");
    ensure!(
        preset.position.iter().all(|value| value.is_finite())
            && preset.target.iter().all(|value| value.is_finite()),
        "机位 {} 的 position/target 含非有限值",
        preset.id
    );
    ensure!(
        preset.fov_y.is_finite() && preset.fov_y > 0.0 && preset.fov_y < 180.0,
        "机位 {} 的垂直 FOV（fov_y）必须在 0 到 180 度之间，收到 {}",
        preset.id,
        preset.fov_y
    );
    let dx = preset.position[0] - preset.target[0];
    let dy = preset.position[1] - preset.target[1];
    let dz = preset.position[2] - preset.target[2];
    ensure!(
        (dx * dx + dy * dy + dz * dz).sqrt() > 1e-6,
        "机位 {} 的 position 与 target 不能重合",
        preset.id
    );
    if let Some(rotation) = preset.rotation {
        ensure!(
            rotation.iter().all(|value| value.is_finite())
                && rotation.iter().map(|value| value * value).sum::<f32>() > 1e-12,
            "机位 {} 的 rotation 必须是 4 个有限数值且不能为零四元数",
            preset.id
        );
    }
    match (preset.near, preset.far) {
        (Some(near), Some(far)) => {
            ensure!(
                near.is_finite() && near > 0.0,
                "机位 {} 的近裁面（near）必须是大于 0 的有限数值，收到 {}",
                preset.id,
                near
            );
            ensure!(
                far.is_finite() && far > near,
                "机位 {} 的远裁面（far）必须大于近裁面（near），收到 {} 与 {}",
                preset.id,
                far,
                near
            );
        }
        (None, None) => {}
        _ => bail!("机位 {} 的 near 与 far 必须同时提供", preset.id),
    }
    match &preset.target_object {
        Some(target) => ensure!(
            !target.trim().is_empty() && !target.chars().any(char::is_whitespace),
            "机位 {} 的 target_object 必须是有效对象 ID，收到 {:?}",
            preset.id,
            target
        ),
        None => {}
    }
    if preset.mode == CameraMode::Target {
        ensure!(
            preset.target_object.is_some(),
            "机位 {} 的目标观察模式（mode=target）需要 target_object",
            preset.id
        );
    }
    if let Some(transition) = preset.transition_secs {
        ensure!(
            transition.is_finite() && transition >= 0.0,
            "机位 {} 的 transition_secs 必须是大于或等于 0 的有限数值，收到 {}",
            preset.id,
            transition
        );
    }
    Ok(())
}

/// 把已校验的机位转成稳定 JSON 条目；新字段按需写出。
pub fn preset_to_json(preset: &CameraPreset) -> Result<Value> {
    validate_camera_preset(preset)?;
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(preset.id.clone()));
    object.insert("position".to_string(), vector3_json(preset.position));
    object.insert("target".to_string(), vector3_json(preset.target));
    if let Some(rotation) = preset.rotation {
        object.insert(
            "rotation".to_string(),
            Value::Array(rotation.iter().map(|value| number(*value)).collect()),
        );
    }
    object.insert("fov_y".to_string(), number(preset.fov_y));
    if let (Some(near), Some(far)) = (preset.near, preset.far) {
        object.insert("near".to_string(), number(near));
        object.insert("far".to_string(), number(far));
    }
    if let Some(aspect) = preset.aspect {
        object.insert(
            "aspect".to_string(),
            Value::String(aspect.as_str().to_string()),
        );
    }
    object.insert(
        "mode".to_string(),
        Value::String(preset.mode.as_str().to_string()),
    );
    if let Some(target_object) = &preset.target_object {
        object.insert(
            "target_object".to_string(),
            Value::String(target_object.clone()),
        );
    }
    if let Some(transition) = preset.transition_secs {
        object.insert("transition_secs".to_string(), number(transition));
    }
    Ok(Value::Object(object))
}

/// 仅含旧 v1 字段的条目（测试与旧工具使用）。
pub fn legacy_camera_json(id: &str, position: [f32; 3], target: [f32; 3], fov_y: f32) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(id.to_string()));
    object.insert("position".to_string(), vector3_json(position));
    object.insert("target".to_string(), vector3_json(target));
    object.insert("fov_y".to_string(), number(fov_y));
    Value::Object(object)
}

/// 从给定 order 的字节构造固定范围的相机 JSON 数组，供测试和种子构造复用。
pub fn cameras_json(entries: impl IntoIterator<Item = CameraPreset>) -> Result<Value> {
    let mut out = Vec::new();
    for entry in entries {
        out.push(preset_to_json(&entry)?);
    }
    Ok(Value::Array(out))
}

/// 在 cameras 数组末尾追加一个机位，返回其下标。
pub fn append_camera_entry(cameras: &mut Value, preset: &CameraPreset) -> Result<usize> {
    let entry = preset_to_json(preset)?;
    let entries = cameras
        .as_array_mut()
        .ok_or_else(|| anyhow!("场景字段 cameras 必须是数组"))?;
    ensure!(
        !entries
            .iter()
            .any(|item| item.get("id").and_then(Value::as_str) == Some(preset.id.as_str())),
        "机位 ID 重复：{}",
        preset.id
    );
    entries.push(entry);
    Ok(entries.len() - 1)
}

/// 用新预设替换同 ID 条目，保留该条目里未认识的额外字段；返回下标。
pub fn replace_camera_entry(cameras: &mut Value, preset: &CameraPreset) -> Result<usize> {
    let entry = preset_to_json(preset)?;
    let entries = cameras
        .as_array_mut()
        .ok_or_else(|| anyhow!("场景字段 cameras 必须是数组"))?;
    let (index, existing) = entries
        .iter_mut()
        .enumerate()
        .find(|(_, item)| item.get("id").and_then(Value::as_str) == Some(preset.id.as_str()))
        .ok_or_else(|| anyhow!("机位 {} 不存在，无法更新", preset.id))?;
    let existing_object = existing
        .as_object_mut()
        .ok_or_else(|| anyhow!("场景字段 cameras 第 {} 项必须是对象", index + 1))?;
    for key in [
        "id",
        "position",
        "target",
        "rotation",
        "fov_y",
        "near",
        "far",
        "aspect",
        "mode",
        "target_object",
        "transition_secs",
    ] {
        existing_object.remove(key);
    }
    if let Value::Object(entry_object) = entry {
        for (key, value) in entry_object {
            existing_object.insert(key, value);
        }
    }
    Ok(index)
}

/// 删除指定 ID 的机位条目，返回被删除的原文；找不到时报错。
pub fn remove_camera_entry(cameras: &mut Value, id: &str) -> Result<Value> {
    let entries = cameras
        .as_array_mut()
        .ok_or_else(|| anyhow!("场景字段 cameras 必须是数组"))?;
    let index = entries
        .iter()
        .position(|item| item.get("id").and_then(Value::as_str) == Some(id))
        .ok_or_else(|| anyhow!("机位 {id} 不存在，无法删除"))?;
    Ok(entries.remove(index))
}

/// 写 default_camera 引用；None 写 null。
pub fn default_camera_json(id: Option<&str>) -> Value {
    match id {
        Some(id) => Value::String(id.to_string()),
        None => Value::Null,
    }
}

fn parse_camera_fields(object: &Map<String, Value>, id: &str) -> Result<CameraPreset> {
    let position = parse_camera_vector(object, id, "position")?;
    let target = parse_camera_vector(object, id, "target")?;
    let fov = object
        .get("fov_y")
        .ok_or_else(|| anyhow!("机位 {id} 缺少 fov_y"))?
        .as_f64()
        .ok_or_else(|| anyhow!("机位 {id} 的 fov_y 必须是数值"))?;
    ensure!(
        fov.is_finite() && fov > 0.0 && fov < 180.0,
        "机位 {id} 的垂直 FOV（fov_y）必须在 0 到 180 度之间，收到 {fov}"
    );
    let fov_y = fov as f32;
    ensure!(
        fov_y.is_finite() && fov_y > 0.0 && fov_y < 180.0,
        "机位 {id} 的垂直 FOV（fov_y）超出可表示范围"
    );
    let dx = position[0] - target[0];
    let dy = position[1] - target[1];
    let dz = position[2] - target[2];
    ensure!(
        (dx * dx + dy * dy + dz * dz).sqrt() > 1e-6,
        "机位 {id} 的 position 与 target 不能重合"
    );
    let rotation = match object.get("rotation") {
        None => None,
        Some(value) => Some(parse_camera_rotation(value, id)?),
    };
    let near = match object.get("near") {
        None => None,
        Some(value) => Some(parse_camera_scalar(value, id, "near")?),
    };
    let far = match object.get("far") {
        None => None,
        Some(value) => Some(parse_camera_scalar(value, id, "far")?),
    };
    match (near, far) {
        (Some(near), Some(far)) => {
            ensure!(
                near > 0.0,
                "机位 {id} 的近裁面（near）必须是大于 0 的有限数值，收到 {near}"
            );
            ensure!(
                far > near,
                "机位 {id} 的远裁面（far）必须大于近裁面（near），收到 {far} 与 {near}"
            );
        }
        (None, None) => {}
        _ => bail!("机位 {id} 的 near 与 far 必须同时提供"),
    }
    let aspect = match object.get("aspect") {
        None => None,
        Some(Value::String(text)) => Some(OutputAspect::parse_str(text).ok_or_else(|| {
            anyhow!("机位 {id} 的 aspect 必须是 \"16:9\" 或 \"9:16\"，收到 {text:?}")
        })?),
        Some(_) => bail!("机位 {id} 的 aspect 必须是 \"16:9\" 或 \"9:16\""),
    };
    let mode = match object.get("mode") {
        None => CameraMode::Free,
        Some(Value::String(text)) => CameraMode::parse_str(text).ok_or_else(|| {
            anyhow!("机位 {id} 的 mode 必须是 free/orbit/fixed/target 之一，收到 {text:?}")
        })?,
        Some(_) => bail!("机位 {id} 的 mode 必须是字符串 free/orbit/fixed/target"),
    };
    let target_object = match object.get("target_object") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => {
            ensure!(
                !text.trim().is_empty() && !text.chars().any(char::is_whitespace),
                "机位 {id} 的 target_object 必须是有效对象 ID，收到 {text:?}"
            );
            Some(text.clone())
        }
        Some(_) => bail!("机位 {id} 的 target_object 必须是字符串"),
    };
    if mode == CameraMode::Target {
        ensure!(
            target_object.is_some(),
            "机位 {id} 的目标观察模式（mode=target）需要 target_object"
        );
    }
    let transition_secs = match object.get("transition_secs") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let number = parse_camera_scalar(value, id, "transition_secs")?;
            ensure!(
                number >= 0.0,
                "机位 {id} 的 transition_secs 必须是大于或等于 0 的有限数值，收到 {number}"
            );
            Some(number)
        }
    };
    Ok(CameraPreset {
        id: id.to_string(),
        position,
        target,
        rotation,
        fov_y,
        near,
        far,
        aspect,
        mode,
        target_object,
        transition_secs,
    })
}

fn parse_camera_rotation(value: &Value, id: &str) -> Result<[f32; 4]> {
    let array = value
        .as_array()
        .ok_or_else(|| anyhow!("机位 {id} 的 rotation 必须是 4 个有限数值且不能为零四元数"))?;
    ensure!(
        array.len() == 4,
        "机位 {id} 的 rotation 必须是 4 个有限数值且不能为零四元数，收到 {} 个",
        array.len()
    );
    let mut out = [0.0f32; 4];
    let mut sum = 0.0f64;
    for (index, item) in array.iter().enumerate() {
        let number = item
            .as_f64()
            .filter(|number| number.is_finite())
            .ok_or_else(|| anyhow!("机位 {id} 的 rotation 第 {} 项不是有限数值", index + 1))?;
        let converted = number as f32;
        ensure!(
            converted.is_finite(),
            "机位 {id} 的 rotation 第 {} 项超出单精度范围",
            index + 1
        );
        out[index] = converted;
        sum += f64::from(converted) * f64::from(converted);
    }
    ensure!(
        sum > 1e-12,
        "机位 {id} 的 rotation 必须是 4 个有限数值且不能为零四元数"
    );
    Ok(out)
}

fn parse_camera_scalar(value: &Value, id: &str, field: &str) -> Result<f32> {
    let number = value
        .as_f64()
        .filter(|number| number.is_finite())
        .ok_or_else(|| anyhow!("机位 {id} 的 {field} 必须是有限数值"))?;
    let converted = number as f32;
    ensure!(converted.is_finite(), "机位 {id} 的 {field} 超出单精度范围");
    Ok(converted)
}

fn parse_camera_vector(object: &Map<String, Value>, id: &str, field: &str) -> Result<[f32; 3]> {
    let array = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("机位 {id} 的 {field} 必须是 3 个数值的数组"))?;
    ensure!(
        array.len() == 3,
        "机位 {id} 的 {field} 必须是 3 个数值，收到 {} 个",
        array.len()
    );
    let mut out = [0.0f32; 3];
    for (index, value) in array.iter().enumerate() {
        let number = value
            .as_f64()
            .filter(|number| number.is_finite())
            .ok_or_else(|| anyhow!("机位 {id} 的 {field} 第 {} 项不是有限数值", index + 1))?;
        let converted = number as f32;
        ensure!(
            converted.is_finite(),
            "机位 {id} 的 {field} 第 {} 项超出单精度范围",
            index + 1
        );
        out[index] = converted;
    }
    Ok(out)
}

fn number(value: f32) -> Value {
    Value::from(value)
}

fn vector3_json(vector: [f32; 3]) -> Value {
    Value::Array(vector.iter().map(|value| number(*value)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample(id: &str) -> Value {
        json!({
            "id": id,
            "position": [0.0, 1.0, 4.0],
            "target": [0.0, 0.0, 0.0],
            "fov_y": 50.0
        })
    }

    #[test]
    fn legacy_camera_defaults_keep_old_behavior() {
        let config = interpret_cameras(&json!([sample("cam-1")]), &json!("cam-1")).unwrap();
        assert_eq!(config.default_camera.as_deref(), Some("cam-1"));
        let preset = config.get("cam-1").unwrap();
        assert_eq!(preset.mode, CameraMode::Free);
        assert_eq!(preset.aspect, None);
        assert_eq!(preset.near, None);
        assert_eq!(preset.far, None);
        assert_eq!(preset.rotation, None);
    }

    #[test]
    fn extended_fields_parse_and_roundtrip() {
        let value = json!([{
            "id": "cam-1",
            "position": [1.0, 2.0, 3.0],
            "target": [0.0, 0.0, 0.0],
            "fov_y": 45.0,
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "near": 0.1,
            "far": 80.0,
            "aspect": "9:16",
            "mode": "target",
            "target_object": "orb",
            "transition_secs": 0.5,
            "future_field": {"keep": true}
        }]);
        let config = interpret_cameras(&value, &json!("cam-1")).unwrap();
        let preset = config.get("cam-1").unwrap();
        assert_eq!(preset.aspect, Some(OutputAspect::Portrait9x16));
        assert_eq!(preset.mode, CameraMode::Target);
        assert_eq!(preset.target_object.as_deref(), Some("orb"));
        assert_eq!(preset.transition_secs, Some(0.5));
        let updated = preset_to_json(preset).unwrap();
        assert_eq!(updated["aspect"], json!("9:16"));
        assert!(updated.get("future_field").is_none());
    }

    #[test]
    fn invalid_camera_fields_are_rejected() {
        let bad_cases = [
            (
                json!([{"id":"c","position":[0,0,0],"target":[0,0,0],"fov_y":45}]),
                "重合",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":0}]),
                "FOV",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"near":0,"far":10}]),
                "near",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"near":10,"far":10}]),
                "far",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"near":1}]),
                "同时提供",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"rotation":[0,0,0,0]}]),
                "rotation",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"aspect":"4:3"}]),
                "aspect",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"mode":"pan"}]),
                "mode",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"mode":"target"}]),
                "target_object",
            ),
            (
                json!([{"id":"c","position":[0,0,1],"target":[0,0,0],"fov_y":45,"transition_secs":-1}]),
                "transition_secs",
            ),
        ];
        for (value, expected) in bad_cases {
            let error = interpret_cameras(&value, &Value::Null).unwrap_err();
            let message = format!("{error:#}");
            assert!(message.contains(expected), "缺少 {expected}: {message}");
        }
    }

    #[test]
    fn update_preserves_unknown_fields_and_duplicate_id_is_rejected() {
        let mut cameras = json!([{
            "id": "cam-1",
            "position": [0.0, 1.0, 4.0],
            "target": [0.0, 0.0, 0.0],
            "fov_y": 50.0,
            "custom": "keep"
        }]);
        let config = interpret_cameras(&cameras, &Value::Null).unwrap();
        let mut preset = config.get("cam-1").unwrap().clone();
        preset.fov_y = 60.0;
        replace_camera_entry(&mut cameras, &preset).unwrap();
        assert_eq!(cameras[0]["custom"], json!("keep"));
        assert_eq!(cameras[0]["fov_y"], json!(60.0));
        let mut fresh = preset.clone();
        fresh.id = "cam-2".into();
        append_camera_entry(&mut cameras, &fresh).unwrap();
        assert_eq!(cameras.as_array().unwrap().len(), 2);
        let duplicate = append_camera_entry(&mut cameras, &fresh).unwrap_err();
        assert!(format!("{duplicate:#}").contains("重复"));
    }
}
