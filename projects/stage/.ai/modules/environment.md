# 环境层

首查 `src/environment/mod.rs` 中的 `resolve_lighting`；HDRI 解码在 `src/environment/hdr.rs` 的 `decode_hdr`，图像照明预计算在 `src/environment/ibl.rs` 的 `build_ibl`。

| 文件 | 职责 |
|---|---|
| `src/environment/mod.rs` | 环境层声明与导出；`LightFrame` / `EnvLayerFrame` / `FrameLighting` 求值（方向归一化、锥角转余弦、旋转角转弧度），`resolve_lighting` 把作者配置与已解码环境图变成一帧参数，`environment_active` 与 `environment_needs_image` 判断环境是否真的生效；`MAX_LIGHTS` 为 8（手动灯截断上限），`FrameLighting::manual_lights()` / `daylight_light()` 区分作者手动灯与末尾合成光，`daylight` 另占渲染层独立槽位 |
| `src/environment/hdr.rs` | Radiance RGBE（`.hdr`）解码：只支持 `-Y <高> +X <宽>` 排列与 32 位 RLE 扫描线（平坦扫描线也接受），其他排列或 `FORMAT` 返回带定位的错误；结果是线性 f32 辐射度，行 0 为顶部 |
| `src/environment/ibl.rs` | 图像照明预计算（纯 CPU、固定采样序列、可复跑）：漫反射按余弦核卷积成 32×16 辐照度图（存 `辐照度 / π`）；镜面按 GGX 重要性采样预滤波成 5 级 mip（第 0 级是原图降采样，第 1..4 级对应粗糙度 0.25..1） |
| `src/environment/daylight.rs` | P7 自动昼夜纯时间逻辑：`LocalTimeSample`（年月日/时分秒/毫秒/UTC 偏移，瞬态不落盘，校验闰年与偏移 ±14:00，`parse`/`format`/`reference_clock`/`with_time_of_day`、`seconds_of_day`）；`DaylightPreset::DemoCycle` 首版非天文连续日周期曲线（`θ=2π(s−21600)/86400`、`t=sinθ`、`intensity=0.18+(3.5−0.18)·smoothstep((t+1)/2)`、`kelvin=2800+5200t²−1500t`、方向 `(-0.75cosθ,-0.65−0.35t,-0.25)` 归一化、演示仰角 `70°·t`、黑体色温拟合转线性 RGB）；`DaylightEval::evaluate`/`summary` 与 `kelvin_to_linear_rgb`，午夜两侧连续 |
| `src/environment/host_clock.rs` | P7 宿主本地时间采样 `host_local_time`：Windows 用 `GetLocalTime` 与 `GetTimeZoneInformation`，经平台无关 `active_bias_minutes` 按 Windows 语义求当前西向 bias（`TIME_ZONE_ID_STANDARD = Bias + StandardBias`、`TIME_ZONE_ID_DAYLIGHT = Bias + DaylightBias`、`TIME_ZONE_ID_UNKNOWN = Bias`，未知状态码报错），取负得到 UTC 偏移并限制 -14:00..+14:00，失败返回错误不 panic；非 Windows 回退 UTC 样本便于编译与单测；单测覆盖非零 StandardBias、夏令、未知状态、负 bias 与错误状态；与镜头过渡/帧间隔单调时钟完全分离 |

环境层只做纯计算，不持有 GPU 句柄、不写盘。纹理上传与采样在 `src/render/lit/env.rs`；环境旋转在着色器里对采样方向做，不改预计算图，因此背景与照明可以各用各的旋转角。环境图缺失时背景与照明自动失效，由调用方在报告里说明。P7 起 `FrameLighting` 增加 `daylight: Option<DaylightEval>` 与 `max_lights`：`resolve_lighting` 等价于 `resolve_lighting_at(..., None)` 保持旧场景与关闭状态结果不变；仅当 `environment.daylight.enabled` 且给出时间样本时追加合成方向光（`id="daylight"`、`cast_shadow=false`、颜色/强度/方向取 `DaylightEval`），排在手动灯末尾且不写回作者灯光表。R2 起手动灯填满 `MAX_LIGHTS=8` 时合成光使用渲染层独立第 9 槽位，不再被丢弃也不替换手动灯；手动灯超过 8 盏仍只取前 8 盏并计入丢弃数。
