//! 场景层：灯光与环境描述（v1 扩展，向后兼容）。
//!
//! 场景文档的 `lights` 与 `environment` 在 P3 只是原样保留的作者配置。本模块给出
//! P4 的解释规则，**不改变存储语义**：解释失败或含未知字段的条目一律标记为「未解释」，
//! 原 JSON 原样保留并写回，渲染时忽略，同时把原因列进诊断，绝不静默丢弃。
//!
//! ## 字段、单位与默认值
//!
//! 灯光条目（`lights` 数组的每一项）：
//!
//! | 字段 | 类型 | 单位与含义 | 默认值 |
//! |---|---|---|---|
//! | `id` | 字符串 | 稳定 ID，非空且不含空白，条目内唯一 | 必填 |
//! | `kind` | `directional`/`point`/`spot` | 灯型 | 必填 |
//! | `color` | 3 个数 | 线性 RGB，各通道 0..1（不是 sRGB） | `[1,1,1]` |
//! | `intensity` | 数 | 方向光：辐照度系数；点光与聚光：发光强度，按平方反比衰减 | `1.0` |
//! | `enabled` | 布尔 | 是否参与照明 | `true` |
//! | `cast_shadow` | 布尔 | 是否投射实时阴影 | `true` |
//! | `position` | 3 个数 | 世界坐标，米 | `[0,0,0]` |
//! | `direction` | 3 个数 | 光线行进方向，解析时归一化；方向光与聚光必用 | `[0,-1,0]` |
//! | `range` | 数 | 点光与聚光的有效范围，米（>0） | `10.0` |
//! | `inner_angle_deg` | 数 | 聚光内锥半角，度 | `20.0` |
//! | `outer_angle_deg` | 数 | 聚光外锥半角，度，0 ≤ 内 < 外 ≤ 90 | `35.0` |
//! | `shadow_bias` | 数 | 缺省：线性光空间深度范围中的常量偏移（0..1）；旧 v1 显式且无模式标记：旧 NDC 深度常量 | `0.0001`（线性）/ `0.002`（旧语义） |
//! | `shadow_normal_bias` | 数 | 沿表面法线的世界空间偏移，米（两种语义同单位） | `0.001`（线性）/ `0.02`（旧语义） |
//! | `shadow_bias_mode` | 字符串 | 可选兼容标记：`linear`（当前线性算法）或 `legacy`（旧 v1 NDC 语义）；省略时按是否显式写 `shadow_bias` 判断，不按数值猜模式 | 省略 |
//!
//! 阴影偏移兼容规则：缺省（未写 `shadow_bias` 且无模式标记）沿用当前线性光空间深度算法；
//! 旧 v1 显式 `shadow_bias`（含 0）且无模式标记时沿用旧 NDC 深度比较语义，不叠加当前坡度/纹素项，
//! 未写的 `shadow_normal_bias` 沿用旧默认 0.02 米。`shadow_bias_mode: "legacy"` 显式选择旧语义，
//! `shadow_bias_mode: "linear"` 强制当前线性算法；线性模式序列化时自动写出该标记，避免新默认灯
//! 编辑后因自动补出 `shadow_bias` 字段而在重开时误切旧算法，旧语义不写标记以保持 v1 字段集合。
//!
//! 环境对象（`environment`）：
//!
//! | 字段 | 类型 | 单位与含义 | 默认值 |
//! |---|---|---|---|
//! | `hdri` | 字符串或 null | 相对场景文件目录的 HDRI（Radiance `.hdr`）路径 | `null` |
//! | `background.enabled` | 布尔 | 是否把 HDRI 画成背景 | `false` |
//! | `background.intensity` | 数 | 背景辐射度线性倍率 | `1.0` |
//! | `background.rotation_deg` | 数 | 绕 +Y 轴旋转角，度，俯视逆时针为正 | `0.0` |
//! | `lighting.enabled` | 布尔 | 是否用 HDRI 做漫反射与镜面 IBL | `false` |
//! | `lighting.intensity` | 数 | IBL 贡献的线性倍率 | `1.0` |
//! | `lighting.rotation_deg` | 数 | IBL 采样方向绕 +Y 轴旋转角，度 | `0.0` |
//! | `exposure` | 数 | 曝光线性倍率，色调映射前乘到线性辐射度上 | `1.0` |
//! | `tonemap` | `none`/`reinhard`/`aces` | 色调映射算子 | `none` |
//! | `daylight.enabled` | 布尔 | 是否启用自动昼夜合成光 | `false`（`daylight` 缺省即关闭） |
//! | `daylight.preset` | `demo_cycle` | 自动昼夜预设（首版仅非天文演示日周期） | `demo_cycle` |
//!
//! `daylight` 是可选增量字段：旧场景不写该字段时，解释、摘要、序列化与渲染结果保持原样。
//! 该对象只保存开关与预设，不保存任何固定或现实采样时刻；未知字段会让整个环境未解释。
//!
//! ## 验证口径
//!
//! - 文件里出现未知字段、类型不符或越界数值时，该条目（或整个环境对象）标记为未解释：
//!   不参与渲染、不被编辑命令改写，原因写进诊断。
//! - 编辑命令写入的条目总是显式写出全部字段，数值在命令入口校验。
//! - 渲染是否走光照路径由 `LightingConfig::is_lit` 决定：至少一盏已解释的灯，
//!   或环境里 background/lighting 任一为 true，或 daylight.enabled 为 true。
//!   没有灯光配置的场景保持 P1 的无光照画面。

use anyhow::{Result, bail, ensure};
use serde_json::{Map, Value};

/// 灯型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}

impl LightKind {
    pub fn as_str(self) -> &'static str {
        match self {
            LightKind::Directional => "directional",
            LightKind::Point => "point",
            LightKind::Spot => "spot",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "directional" => Some(LightKind::Directional),
            "point" => Some(LightKind::Point),
            "spot" => Some(LightKind::Spot),
            _ => None,
        }
    }
}

/// 阴影深度偏移语义。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShadowBiasMode {
    /// 当前线性光空间深度范围偏移，附带坡度/纹素项。
    Linear,
    /// 旧 v1 显式 `shadow_bias` 的 NDC 深度常量比较，不附带坡度项。
    Legacy,
}

impl ShadowBiasMode {
    pub fn as_str(self) -> &'static str {
        match self {
            ShadowBiasMode::Linear => "linear",
            ShadowBiasMode::Legacy => "legacy",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "linear" => Some(ShadowBiasMode::Linear),
            "legacy" => Some(ShadowBiasMode::Legacy),
            _ => None,
        }
    }
}

/// 色调映射算子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tonemap {
    /// 线性裁剪：不做压缩，超出 1 的部分截断。
    None,
    /// Reinhard：`c / (1 + c)`。
    Reinhard,
    /// ACES 拟合（Narkowicz）。
    Aces,
}

impl Tonemap {
    pub fn as_str(self) -> &'static str {
        match self {
            Tonemap::None => "none",
            Tonemap::Reinhard => "reinhard",
            Tonemap::Aces => "aces",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Tonemap::None),
            "reinhard" => Some(Tonemap::Reinhard),
            "aces" => Some(Tonemap::Aces),
            _ => None,
        }
    }

    /// 着色器里的算子编号。
    pub fn code(self) -> f32 {
        match self {
            Tonemap::None => 0.0,
            Tonemap::Reinhard => 1.0,
            Tonemap::Aces => 2.0,
        }
    }
}

/// 自动昼夜预设。首版只提供非天文精度的连续演示日周期。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaylightPreset {
    /// 24 小时连续演示曲线：以本地时间驱动方向、强度与色温。
    DemoCycle,
}

impl DaylightPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            DaylightPreset::DemoCycle => "demo_cycle",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DaylightPreset::DemoCycle => "演示日周期",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "demo_cycle" => Some(DaylightPreset::DemoCycle),
            _ => None,
        }
    }
}

/// 自动昼夜作者设置：独立开关与预设。任何采样时刻都不属于作者配置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaylightDesc {
    pub enabled: bool,
    pub preset: DaylightPreset,
}

impl Default for DaylightDesc {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: DaylightPreset::DemoCycle,
        }
    }
}

impl DaylightDesc {
    /// 只序列化开关与预设，不写入任何时间样本。
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("enabled".into(), Value::Bool(self.enabled));
        map.insert("preset".into(), Value::String(self.preset.as_str().into()));
        Value::Object(map)
    }
}

/// 一盏灯的作者描述。字段含义与默认值见模块文档。
#[derive(Debug, Clone, PartialEq)]
pub struct LightDesc {
    pub id: String,
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub enabled: bool,
    pub cast_shadow: bool,
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub range: f32,
    pub inner_angle_deg: f32,
    pub outer_angle_deg: f32,
    pub shadow_bias: f32,
    pub shadow_normal_bias: f32,
    pub shadow_bias_mode: ShadowBiasMode,
}

impl LightDesc {
    /// 一盏带默认值的灯；方向与位置随后由调用方设置。
    pub fn new(id: &str, kind: LightKind) -> Result<Self> {
        let light = Self {
            id: id.to_string(),
            kind,
            color: [1.0, 1.0, 1.0],
            intensity: 1.0,
            enabled: true,
            cast_shadow: true,
            position: [0.0, 0.0, 0.0],
            direction: [0.0, -1.0, 0.0],
            range: 10.0,
            inner_angle_deg: 20.0,
            outer_angle_deg: 35.0,
            shadow_bias: 0.0001,
            shadow_normal_bias: 0.001,
            shadow_bias_mode: ShadowBiasMode::Linear,
        };
        light.validate()?;
        Ok(light)
    }

    /// 校验全部字段：ID、数值有限、取值范围与方向非零。
    pub fn validate(&self) -> Result<()> {
        validate_id(&self.id)?;
        for value in self.color {
            ensure!(
                value.is_finite() && (0.0..=1.0).contains(&value),
                "灯光 {} 的颜色通道必须在 0..1 之间，收到 {value}",
                self.id
            );
        }
        ensure!(
            self.intensity.is_finite() && self.intensity >= 0.0,
            "灯光 {} 的强度必须是非负有限值，收到 {}",
            self.id,
            self.intensity
        );
        ensure!(
            self.position.iter().all(|value| value.is_finite()),
            "灯光 {} 的位置含非有限值",
            self.id
        );
        ensure!(
            self.direction.iter().all(|value| value.is_finite()),
            "灯光 {} 的方向含非有限值",
            self.id
        );
        let length = (self.direction[0] * self.direction[0]
            + self.direction[1] * self.direction[1]
            + self.direction[2] * self.direction[2])
            .sqrt();
        ensure!(length > 1e-6, "灯光 {} 的方向不能为零向量", self.id);
        ensure!(
            self.range.is_finite() && self.range > 0.0,
            "灯光 {} 的范围必须大于 0，收到 {}",
            self.id,
            self.range
        );
        ensure!(
            self.inner_angle_deg.is_finite()
                && self.outer_angle_deg.is_finite()
                && self.inner_angle_deg >= 0.0
                && self.inner_angle_deg < self.outer_angle_deg
                && self.outer_angle_deg <= 90.0,
            "灯光 {} 的锥角必须满足 0 ≤ 内角 < 外角 ≤ 90 度，收到 {} 与 {}",
            self.id,
            self.inner_angle_deg,
            self.outer_angle_deg
        );
        ensure!(
            self.shadow_bias.is_finite() && (0.0..=0.1).contains(&self.shadow_bias),
            "灯光 {} 的阴影偏移必须在 0..0.1 之间，收到 {}",
            self.id,
            self.shadow_bias
        );
        ensure!(
            self.shadow_normal_bias.is_finite() && (0.0..=1.0).contains(&self.shadow_normal_bias),
            "灯光 {} 的法线偏移必须在 0..1 米之间，收到 {}",
            self.id,
            self.shadow_normal_bias
        );
        Ok(())
    }

    /// 归一化后的方向。
    pub fn normalized_direction(&self) -> [f32; 3] {
        let length = (self.direction[0] * self.direction[0]
            + self.direction[1] * self.direction[1]
            + self.direction[2] * self.direction[2])
            .sqrt()
            .max(1e-6);
        [
            self.direction[0] / length,
            self.direction[1] / length,
            self.direction[2] / length,
        ]
    }

    /// 序列化成显式写出全部 v1 字段的 JSON 对象；线性模式附带
    /// `shadow_bias_mode` 兼容标记，旧语义不写标记以保持 v1 字段集合。
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".into(), Value::String(self.id.clone()));
        map.insert("kind".into(), Value::String(self.kind.as_str().into()));
        map.insert("color".into(), vector_json(&self.color));
        map.insert("intensity".into(), number_json(self.intensity));
        map.insert("enabled".into(), Value::Bool(self.enabled));
        map.insert("cast_shadow".into(), Value::Bool(self.cast_shadow));
        map.insert("position".into(), vector_json(&self.position));
        map.insert("direction".into(), vector_json(&self.direction));
        map.insert("range".into(), number_json(self.range));
        map.insert("inner_angle_deg".into(), number_json(self.inner_angle_deg));
        map.insert("outer_angle_deg".into(), number_json(self.outer_angle_deg));
        map.insert("shadow_bias".into(), number_json(self.shadow_bias));
        map.insert(
            "shadow_normal_bias".into(),
            number_json(self.shadow_normal_bias),
        );
        if self.shadow_bias_mode == ShadowBiasMode::Linear {
            map.insert(
                "shadow_bias_mode".into(),
                Value::String(self.shadow_bias_mode.as_str().into()),
            );
        }
        Value::Object(map)
    }
}

/// HDRI 的一层控制：背景或照明。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvLayer {
    pub enabled: bool,
    pub intensity: f32,
    pub rotation_deg: f32,
}

impl Default for EnvLayer {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 1.0,
            rotation_deg: 0.0,
        }
    }
}

/// 环境作者描述。字段含义与默认值见模块文档。
#[derive(Debug, Clone, PartialEq)]
pub struct EnvironmentDesc {
    pub hdri: Option<String>,
    pub background: EnvLayer,
    pub lighting: EnvLayer,
    pub exposure: f32,
    pub tonemap: Tonemap,
    /// 可选增量自动昼夜配置；`None` 表示旧场景未配置，保持旧序列化与摘要。
    pub daylight: Option<DaylightDesc>,
}

impl Default for EnvironmentDesc {
    fn default() -> Self {
        Self {
            hdri: None,
            background: EnvLayer::default(),
            lighting: EnvLayer::default(),
            exposure: 1.0,
            tonemap: Tonemap::None,
            daylight: None,
        }
    }
}

impl EnvironmentDesc {
    pub fn validate(&self) -> Result<()> {
        if let Some(path) = &self.hdri {
            ensure!(
                !path.trim().is_empty(),
                "环境 HDRI 路径不能为空字符串（不需要时写 null）"
            );
        }
        for (name, layer) in [("background", self.background), ("lighting", self.lighting)] {
            ensure!(
                layer.intensity.is_finite() && layer.intensity >= 0.0,
                "环境 {name} 的强度必须是非负有限值，收到 {}",
                layer.intensity
            );
            ensure!(
                layer.rotation_deg.is_finite(),
                "环境 {name} 的旋转角必须是有限值"
            );
        }
        ensure!(
            self.exposure.is_finite() && self.exposure > 0.0,
            "环境曝光必须是大于 0 的有限值，收到 {}",
            self.exposure
        );
        Ok(())
    }

    /// 序列化成显式写出全部字段的 JSON 对象。
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "hdri".into(),
            self.hdri
                .as_ref()
                .map_or(Value::Null, |path| Value::String(path.clone())),
        );
        map.insert("background".into(), layer_json(self.background));
        map.insert("lighting".into(), layer_json(self.lighting));
        map.insert("exposure".into(), number_json(self.exposure));
        map.insert(
            "tonemap".into(),
            Value::String(self.tonemap.as_str().into()),
        );
        if let Some(daylight) = self.daylight {
            map.insert("daylight".into(), daylight.to_json());
        }
        Value::Object(map)
    }
}

/// 一条未解释的作者配置：位置与原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredEntry {
    /// `lights` 数组下标；环境整体未解释时为 `None`。
    pub index: Option<usize>,
    pub reason: String,
}

/// 解释后的灯光与环境配置。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LightingConfig {
    pub lights: Vec<LightDesc>,
    /// 环境可解释时为 `Some`；含未知字段或非法值时为 `None`。
    pub environment: Option<EnvironmentDesc>,
    pub ignored: Vec<IgnoredEntry>,
}

impl LightingConfig {
    /// 是否启用自动昼夜（环境未解释或缺省时为 false）。
    pub fn daylight_enabled(&self) -> bool {
        self.environment
            .as_ref()
            .and_then(|environment| environment.daylight)
            .is_some_and(|daylight| daylight.enabled)
    }

    /// 是否走光照渲染路径：至少一盏已解释的灯，或环境里背景/照明/自动昼夜任一开启。
    pub fn is_lit(&self) -> bool {
        !self.lights.is_empty()
            || self.daylight_enabled()
            || self.environment.as_ref().is_some_and(|environment| {
                environment.background.enabled || environment.lighting.enabled
            })
    }

    /// 便于报告的一行摘要。
    pub fn summary(&self) -> String {
        let environment = self.environment.as_ref().map_or_else(
            || "未解释".to_string(),
            |environment| {
                let daylight = environment.daylight.map_or_else(String::new, |daylight| {
                    format!(
                        " 自动昼夜={}({})",
                        if daylight.enabled { "开" } else { "关" },
                        daylight.preset.as_str()
                    )
                });
                format!(
                    "hdri={} 背景={} 照明={} 曝光={} 色调映射={}{daylight}",
                    environment.hdri.as_deref().unwrap_or("无"),
                    environment.background.enabled,
                    environment.lighting.enabled,
                    environment.exposure,
                    environment.tonemap.as_str()
                )
            },
        );
        format!(
            "灯光 {} 盏（未解释 {} 条），环境 {}",
            self.lights.len(),
            self.ignored.len(),
            environment
        )
    }
}

/// 解释文档里的 `lights` 与 `environment`。任何失败都只产生诊断，不返回错误。
pub fn interpret(raw_lights: &Value, raw_environment: &Value) -> LightingConfig {
    let mut config = LightingConfig::default();
    match raw_lights.as_array() {
        Some(entries) => {
            for (index, entry) in entries.iter().enumerate() {
                match interpret_light(entry) {
                    Ok(light) => {
                        if config.lights.iter().any(|other| other.id == light.id) {
                            config.ignored.push(IgnoredEntry {
                                index: Some(index),
                                reason: format!("灯光 ID 重复：{}", light.id),
                            });
                        } else {
                            config.lights.push(light);
                        }
                    }
                    Err(reason) => config.ignored.push(IgnoredEntry {
                        index: Some(index),
                        reason,
                    }),
                }
            }
        }
        None => config.ignored.push(IgnoredEntry {
            index: None,
            reason: "lights 不是数组，整段未解释".into(),
        }),
    }
    match interpret_environment(raw_environment) {
        Ok(environment) => config.environment = Some(environment),
        Err(reason) => config.ignored.push(IgnoredEntry {
            index: None,
            reason: format!("environment 未解释：{reason}"),
        }),
    }
    config
}

/// 解释单个灯光条目；未知字段、类型不符或越界值都算未解释。
pub fn interpret_light(entry: &Value) -> std::result::Result<LightDesc, String> {
    let object = entry
        .as_object()
        .ok_or_else(|| "灯光条目不是对象".to_string())?;
    let unknown = unknown_keys(object, LIGHT_KEYS);
    if !unknown.is_empty() {
        return Err(format!("灯光条目含未知字段：{}", unknown.join("、")));
    }
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "灯光条目缺少字符串 id".to_string())?;
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .and_then(LightKind::parse)
        .ok_or_else(|| "灯光条目缺少有效 kind（directional/point/spot）".to_string())?;
    let has_explicit_bias = object.contains_key("shadow_bias");
    let shadow_bias_mode = match object.get("shadow_bias_mode") {
        None if has_explicit_bias => ShadowBiasMode::Legacy,
        None => ShadowBiasMode::Linear,
        Some(Value::String(value)) => ShadowBiasMode::parse(value).ok_or_else(|| {
            format!("字段 shadow_bias_mode 必须是 linear 或 legacy，收到 {value:?}")
        })?,
        Some(_) => return Err("字段 shadow_bias_mode 必须是字符串 linear 或 legacy".to_string()),
    };
    let (default_bias, default_normal_bias) = match shadow_bias_mode {
        ShadowBiasMode::Linear => (0.0001, 0.001),
        ShadowBiasMode::Legacy => (0.002, 0.02),
    };
    let light = LightDesc {
        id: id.to_string(),
        kind,
        color: vector(object, "color")?.unwrap_or([1.0, 1.0, 1.0]),
        intensity: number(object, "intensity")?.unwrap_or(1.0),
        enabled: boolean(object, "enabled")?.unwrap_or(true),
        cast_shadow: boolean(object, "cast_shadow")?.unwrap_or(true),
        position: vector(object, "position")?.unwrap_or([0.0, 0.0, 0.0]),
        direction: vector(object, "direction")?.unwrap_or([0.0, -1.0, 0.0]),
        range: number(object, "range")?.unwrap_or(10.0),
        inner_angle_deg: number(object, "inner_angle_deg")?.unwrap_or(20.0),
        outer_angle_deg: number(object, "outer_angle_deg")?.unwrap_or(35.0),
        shadow_bias: number(object, "shadow_bias")?.unwrap_or(default_bias),
        shadow_normal_bias: number(object, "shadow_normal_bias")?.unwrap_or(default_normal_bias),
        shadow_bias_mode,
    };
    light.validate().map_err(|error| format!("{error:#}"))?;
    Ok(light)
}

/// 解释环境对象；未知字段或非法值让整个对象不可解释。
pub fn interpret_environment(entry: &Value) -> std::result::Result<EnvironmentDesc, String> {
    let object = entry
        .as_object()
        .ok_or_else(|| "environment 不是对象".to_string())?;
    let unknown = unknown_keys(object, ENVIRONMENT_KEYS);
    if !unknown.is_empty() {
        return Err(format!("含未知字段：{}", unknown.join("、")));
    }
    let hdri = match object.get("hdri") {
        None | Some(Value::Null) => None,
        Some(Value::String(path)) => Some(path.clone()),
        Some(_) => return Err("hdri 必须是字符串或 null".into()),
    };
    let environment = EnvironmentDesc {
        hdri,
        background: layer(object, "background")?,
        lighting: layer(object, "lighting")?,
        exposure: number(object, "exposure")?.unwrap_or(1.0),
        tonemap: match object.get("tonemap") {
            None => Tonemap::None,
            Some(Value::String(name)) => {
                Tonemap::parse(name).ok_or_else(|| format!("未知的 tonemap：{name}"))?
            }
            Some(_) => return Err("tonemap 必须是字符串".into()),
        },
        daylight: daylight(object)?,
    };
    environment
        .validate()
        .map_err(|error| format!("{error:#}"))?;
    Ok(environment)
}

/// 在 `lights` 数组里按 ID 找条目，返回下标与对象；条目必须可解释才允许改写。
pub fn find_editable_light(raw_lights: &Value, id: &str) -> Result<(usize, Map<String, Value>)> {
    let entries = raw_lights
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lights 不是数组，无法修改灯光 {id}"))?;
    for (index, entry) in entries.iter().enumerate() {
        let Some(object) = entry.as_object() else {
            continue;
        };
        if object.get("id").and_then(Value::as_str) != Some(id) {
            continue;
        }
        interpret_light(entry)
            .map_err(|reason| anyhow::anyhow!("灯光 {id} 含未解释内容（{reason}），不能改写"))?;
        return Ok((index, object.clone()));
    }
    bail!("灯光 {id} 不存在")
}

/// 灯光条目允许出现的字段。
const LIGHT_KEYS: &[&str] = &[
    "id",
    "kind",
    "color",
    "intensity",
    "enabled",
    "cast_shadow",
    "position",
    "direction",
    "range",
    "inner_angle_deg",
    "outer_angle_deg",
    "shadow_bias",
    "shadow_normal_bias",
    "shadow_bias_mode",
];

/// 环境对象允许出现的字段。
const ENVIRONMENT_KEYS: &[&str] = &[
    "hdri",
    "background",
    "lighting",
    "exposure",
    "tonemap",
    "daylight",
];

/// 自动昼夜对象允许出现的字段；任何时刻字段都不允许写入场景。
const DAYLIGHT_KEYS: &[&str] = &["enabled", "preset"];

/// 灯光层允许出现的字段。
const LAYER_KEYS: &[&str] = &["enabled", "intensity", "rotation_deg"];

fn unknown_keys(object: &Map<String, Value>, allowed: &[&str]) -> Vec<String> {
    object
        .keys()
        .filter(|key| !allowed.contains(&key.as_str()))
        .cloned()
        .collect()
}

fn layer(object: &Map<String, Value>, name: &str) -> std::result::Result<EnvLayer, String> {
    let Some(value) = object.get(name) else {
        return Ok(EnvLayer::default());
    };
    let layer = value
        .as_object()
        .ok_or_else(|| format!("{name} 必须是对象"))?;
    let unknown = unknown_keys(layer, LAYER_KEYS);
    if !unknown.is_empty() {
        return Err(format!("{name} 含未知字段：{}", unknown.join("、")));
    }
    Ok(EnvLayer {
        enabled: boolean(layer, "enabled")?.unwrap_or(false),
        intensity: number(layer, "intensity")?.unwrap_or(1.0),
        rotation_deg: number(layer, "rotation_deg")?.unwrap_or(0.0),
    })
}

fn daylight(object: &Map<String, Value>) -> std::result::Result<Option<DaylightDesc>, String> {
    let Some(value) = object.get("daylight") else {
        return Ok(None);
    };
    let map = value
        .as_object()
        .ok_or_else(|| "daylight 必须是对象".to_string())?;
    let unknown = unknown_keys(map, DAYLIGHT_KEYS);
    if !unknown.is_empty() {
        return Err(format!("daylight 含未知字段：{}", unknown.join("、")));
    }
    let enabled = boolean(map, "enabled")?.unwrap_or(false);
    let preset = match map.get("preset") {
        None => DaylightPreset::DemoCycle,
        Some(Value::String(name)) => {
            DaylightPreset::parse(name).ok_or_else(|| format!("未知的 daylight.preset：{name}"))?
        }
        Some(_) => return Err("字段 preset 必须是字符串 demo_cycle".into()),
    };
    Ok(Some(DaylightDesc { enabled, preset }))
}

fn number(object: &Map<String, Value>, key: &str) -> std::result::Result<Option<f32>, String> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|number| number.is_finite())
            .map(|number| number as f32)
            .map(Some)
            .ok_or_else(|| format!("字段 {key} 必须是有限数值")),
    }
}

fn boolean(object: &Map<String, Value>, key: &str) -> std::result::Result<Option<bool>, String> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(format!("字段 {key} 必须是布尔值")),
    }
}

fn vector(object: &Map<String, Value>, key: &str) -> std::result::Result<Option<[f32; 3]>, String> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    let array = value
        .as_array()
        .filter(|array| array.len() == 3)
        .ok_or_else(|| format!("字段 {key} 必须是 3 个数值的数组"))?;
    let mut out = [0.0f32; 3];
    for (index, item) in array.iter().enumerate() {
        out[index] = item
            .as_f64()
            .filter(|number| number.is_finite())
            .map(|number| number as f32)
            .ok_or_else(|| format!("字段 {key} 第 {} 项不是有限数值", index + 1))?;
    }
    Ok(Some(out))
}

fn number_json(value: f32) -> Value {
    serde_json::Number::from_f64(f64::from(value)).map_or(Value::Null, Value::Number)
}

fn vector_json(values: &[f32; 3]) -> Value {
    Value::Array(values.iter().map(|value| number_json(*value)).collect())
}

fn layer_json(layer: EnvLayer) -> Value {
    let mut map = Map::new();
    map.insert("enabled".into(), Value::Bool(layer.enabled));
    map.insert("intensity".into(), number_json(layer.intensity));
    map.insert("rotation_deg".into(), number_json(layer.rotation_deg));
    Value::Object(map)
}

/// 校验稳定 ID：非空、无空白。
fn validate_id(id: &str) -> Result<()> {
    ensure!(!id.trim().is_empty(), "灯光 ID 不能为空");
    ensure!(
        !id.chars().any(char::is_whitespace),
        "灯光 ID 不能含空白字符：{id}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn light_json(id: &str) -> Value {
        let mut light = LightDesc::new(id, LightKind::Directional).unwrap();
        light.direction = [0.0, -1.0, 0.0];
        light.to_json()
    }

    #[test]
    fn empty_author_config_is_not_lit_and_keeps_p1_semantics() {
        let config = interpret(&json!([]), &json!({}));
        assert!(!config.is_lit());
        assert!(config.lights.is_empty());
        assert!(config.ignored.is_empty());
        assert_eq!(config.environment, Some(EnvironmentDesc::default()));
    }

    #[test]
    fn p3_placeholder_author_config_is_ignored_with_reasons() {
        let config = interpret(
            &json!([{"id": "key", "type": "directional", "intensity": 1.5}]),
            &json!({"ambient": 0.25, "sky": "dusk"}),
        );
        assert!(!config.is_lit(), "未解释的配置不能让渲染切到光照路径");
        assert!(config.lights.is_empty());
        assert!(config.environment.is_none());
        assert_eq!(config.ignored.len(), 2);
        assert!(config.ignored[0].reason.contains("未知字段"));
        assert!(config.ignored[1].reason.contains("未知字段"));
    }

    #[test]
    fn defaults_fill_missing_fields_and_round_trip() {
        let config = interpret(&json!([{"id": "a", "kind": "point"}]), &json!({}));
        let light = &config.lights[0];
        assert_eq!(light.color, [1.0, 1.0, 1.0]);
        assert_eq!(light.intensity, 1.0);
        assert!(light.enabled && light.cast_shadow);
        assert_eq!(light.range, 10.0);
        assert_eq!(light.shadow_bias, 0.0001);
        assert_eq!(light.shadow_normal_bias, 0.001);
        assert_eq!(light.shadow_bias_mode, ShadowBiasMode::Linear);
        assert_eq!(light.to_json()["shadow_bias_mode"], json!("linear"));
        assert_eq!(interpret_light(&light.to_json()).unwrap(), *light);
    }

    #[test]
    fn explicit_shadow_bias_values_keep_v1_units_and_round_trip() {
        let config = interpret(
            &json!([{
                "id": "lamp",
                "kind": "spot",
                "shadow_bias": 0.002,
                "shadow_normal_bias": 0.02
            }]),
            &json!({}),
        );
        let light = &config.lights[0];
        assert_eq!(light.shadow_bias, 0.002);
        assert_eq!(light.shadow_normal_bias, 0.02);
        assert_eq!(light.shadow_bias_mode, ShadowBiasMode::Legacy);
        assert!(light.to_json().get("shadow_bias_mode").is_none());
        assert_eq!(interpret_light(&light.to_json()).unwrap(), *light);
        let zero = interpret_light(&json!({
            "id": "lamp",
            "kind": "spot",
            "shadow_bias": 0.0,
            "shadow_normal_bias": 0.0
        }))
        .unwrap();
        assert_eq!(zero.shadow_bias, 0.0);
        assert_eq!(zero.shadow_normal_bias, 0.0);
        assert_eq!(zero.shadow_bias_mode, ShadowBiasMode::Legacy);
    }

    #[test]
    fn shadow_bias_mode_marker_keeps_linear_semantics_and_round_trips() {
        let marked = interpret_light(&json!({
            "id": "lamp",
            "kind": "spot",
            "shadow_bias": 0.002,
            "shadow_normal_bias": 0.02,
            "shadow_bias_mode": "linear"
        }))
        .unwrap();
        assert_eq!(marked.shadow_bias_mode, ShadowBiasMode::Linear);
        assert_eq!(marked.shadow_bias, 0.002);
        assert_eq!(marked.shadow_normal_bias, 0.02);
        let saved = marked.to_json();
        assert_eq!(saved["shadow_bias_mode"], json!("linear"));
        assert_eq!(interpret_light(&saved).unwrap(), marked);

        let legacy = interpret_light(&json!({
            "id": "lamp",
            "kind": "spot",
            "shadow_bias_mode": "legacy"
        }))
        .unwrap();
        assert_eq!(legacy.shadow_bias_mode, ShadowBiasMode::Legacy);
        assert_eq!(legacy.shadow_bias, 0.002);
        assert_eq!(legacy.shadow_normal_bias, 0.02);
        assert!(legacy.to_json().get("shadow_bias_mode").is_none());

        let only_bias = interpret_light(&json!({
            "id": "lamp",
            "kind": "spot",
            "shadow_bias": 0.0
        }))
        .unwrap();
        assert_eq!(only_bias.shadow_bias_mode, ShadowBiasMode::Legacy);
        assert_eq!(only_bias.shadow_normal_bias, 0.02);

        let mut default_light = interpret_light(&json!({"id": "fill", "kind": "point"})).unwrap();
        assert_eq!(default_light.shadow_bias_mode, ShadowBiasMode::Linear);
        default_light.enabled = false;
        let edited = default_light.to_json();
        assert_eq!(edited["shadow_bias_mode"], json!("linear"));
        assert_eq!(interpret_light(&edited).unwrap(), default_light);
    }

    #[test]
    fn invalid_values_make_the_entry_uninterpreted() {
        let cases = [
            json!({"id": "a", "kind": "point", "intensity": -1.0}),
            json!({"id": "a", "kind": "spot", "inner_angle_deg": 40.0, "outer_angle_deg": 20.0}),
            json!({"id": "a", "kind": "point", "color": [2.0, 0.0, 0.0]}),
            json!({"id": "a", "kind": "point", "direction": [0.0, 0.0, 0.0]}),
            json!({"id": "a", "kind": "sun"}),
            json!({"id": "a", "kind": "point", "shadow_bias_mode": "unknown"}),
            json!({"id": "a", "kind": "point", "shadow_bias_mode": true}),
            json!({"id": "", "kind": "point"}),
            json!("not an object"),
        ];
        for entry in cases {
            assert!(interpret_light(&entry).is_err(), "{entry} 应判为未解释");
        }
    }

    #[test]
    fn duplicate_ids_keep_the_first_and_report_the_second() {
        let config = interpret(
            &json!([
                {"id": "a", "kind": "point"},
                {"id": "a", "kind": "spot"}
            ]),
            &json!({}),
        );
        assert_eq!(config.lights.len(), 1);
        assert_eq!(config.lights[0].kind, LightKind::Point);
        assert!(config.ignored[0].reason.contains("重复"));
    }

    #[test]
    fn environment_layers_are_independent_and_lit_when_enabled() {
        let config = interpret(
            &json!([]),
            &json!({
                "hdri": "env/studio.hdr",
                "background": {"enabled": true, "intensity": 2.0, "rotation_deg": 90.0},
                "lighting": {"enabled": false},
                "exposure": 1.5,
                "tonemap": "aces"
            }),
        );
        let environment = config.environment.clone().expect("环境应可解释");
        assert!(environment.background.enabled);
        assert!(!environment.lighting.enabled);
        assert_eq!(environment.background.rotation_deg, 90.0);
        assert_eq!(environment.tonemap, Tonemap::Aces);
        assert!(config.is_lit(), "背景开启即走光照路径");
    }

    #[test]
    fn editable_lookup_rejects_uninterpreted_entries() {
        let raw = json!([{"id": "key", "type": "directional"}, {"id": "ok", "kind": "point"}]);
        let error = find_editable_light(&raw, "key").unwrap_err();
        assert!(format!("{error:#}").contains("未解释"));
        let (index, object) = find_editable_light(&raw, "ok").unwrap();
        assert_eq!(index, 1);
        assert_eq!(object.get("id").and_then(Value::as_str), Some("ok"));
        assert!(find_editable_light(&raw, "missing").is_err());
    }

    #[test]
    fn light_validation_rejects_out_of_range_values() {
        let mut light = LightDesc::new("a", LightKind::Spot).unwrap();
        light.outer_angle_deg = 120.0;
        assert!(light.validate().is_err());
        let mut light = LightDesc::new("a", LightKind::Point).unwrap();
        light.range = 0.0;
        assert!(light.validate().is_err());
        let mut light = LightDesc::new("a", LightKind::Point).unwrap();
        light.direction = [0.0, 0.0, 0.0];
        assert!(light.validate().is_err());
        assert!(LightDesc::new("含 空格", LightKind::Point).is_err());
    }

    #[test]
    fn serialized_light_writes_every_field() {
        let json = light_json("sun");
        let object = json.as_object().unwrap();
        assert_eq!(object.len(), LIGHT_KEYS.len());
        for key in LIGHT_KEYS {
            assert!(object.contains_key(*key), "缺少字段 {key}");
        }
    }

    #[test]
    fn daylight_is_optional_and_legacy_environment_serialization_is_unchanged() {
        let legacy = interpret(&json!([]), &json!({}));
        assert_eq!(legacy.environment, Some(EnvironmentDesc::default()));
        assert!(legacy.environment.as_ref().unwrap().daylight.is_none());
        let json = legacy.environment.as_ref().unwrap().to_json();
        assert!(
            json.get("daylight").is_none(),
            "缺省旧场景不应写出 daylight：{json}"
        );
        assert_eq!(
            legacy.summary(),
            "灯光 0 盏（未解释 0 条），环境 hdri=无 背景=false 照明=false 曝光=1 色调映射=none"
        );
        assert!(!legacy.is_lit());

        let disabled = interpret(
            &json!([]),
            &json!({"daylight": {"enabled": false, "preset": "demo_cycle"}}),
        );
        let environment = disabled.environment.clone().expect("显式 daylight 可解释");
        assert_eq!(
            environment.daylight,
            Some(DaylightDesc {
                enabled: false,
                preset: DaylightPreset::DemoCycle,
            })
        );
        assert_eq!(
            environment.daylight.unwrap().to_json(),
            json!({"enabled": false, "preset": "demo_cycle"})
        );
        assert!(!disabled.is_lit(), "自动关闭时不应单独切到光照路径");
        assert!(
            disabled.summary().contains("自动昼夜=关(demo_cycle)"),
            "{}",
            disabled.summary()
        );

        let enabled = interpret(&json!([]), &json!({"daylight": {"enabled": true}}));
        assert_eq!(
            enabled.environment.as_ref().unwrap().daylight,
            Some(DaylightDesc {
                enabled: true,
                preset: DaylightPreset::DemoCycle,
            }),
            "缺省 preset 应取 demo_cycle"
        );
        assert!(enabled.is_lit());
        assert!(enabled.summary().contains("自动昼夜=开(demo_cycle)"));
    }

    #[test]
    fn daylight_object_only_accepts_enabled_and_preset() {
        let defaults = interpret_environment(&json!({"daylight": {}})).unwrap();
        assert_eq!(
            defaults.daylight,
            Some(DaylightDesc {
                enabled: false,
                preset: DaylightPreset::DemoCycle,
            })
        );

        let invalid_objects = [
            json!({"daylight": {"enabled": true, "preset": "sunrise"}}),
            json!({"daylight": {"enabled": true, "preset": 1}}),
            json!({"daylight": {"enabled": "yes"}}),
            json!({"daylight": {"enabled": true, "time": "12:00"}}),
            json!({"daylight": {"enabled": true, "fixed_time": "2026-01-01T12:00:00Z"}}),
            json!({"daylight": {"enabled": true, "host_time": "12:00:00"}}),
            json!({"daylight": {"enabled": true, "hour": 12}}),
            json!({"daylight": {"enabled": true, "utc_offset_minutes": 480}}),
            json!({"daylight": true}),
            json!({"daylight": null}),
        ];
        for raw in invalid_objects {
            let error = interpret_environment(&raw).expect_err("非法 daylight 应让环境未解释");
            assert!(
                error.contains("daylight")
                    || error.contains("enabled")
                    || error.contains("预设")
                    || error.contains("preset"),
                "{raw} 的错误信息应指明 daylight 相关字段：{error}"
            );
            let config = interpret(&json!([]), &raw);
            assert!(
                config.environment.is_none(),
                "{raw} 应使整个环境未解释，不能部分生效"
            );
            assert_eq!(config.ignored.len(), 1);
            assert!(config.ignored[0].reason.contains("environment 未解释"));
            assert!(!config.daylight_enabled());
        }
    }
}
