//! 带骨骼数字人：GLB 资产、人形角色映射、片段采样与动作状态机。
//!
//! 角色接口约定（Studio 人物替换时按此对齐）：
//! - 骨架名称符合常见人形命名（Rigify / Mixamo / ARP 等），或通过 rig_overrides 角色表指定；
//! - 至少包含 Idle 类与 Walk 类原地循环片段，片段名可通过配置覆盖；
//! - 角色面向 +Z、+Y 向上；非米制资产按目标身高统一缩放。

pub mod asset;
pub mod clip;
pub mod performance;
pub mod rig;

pub use asset::{
    AnimationClip, CharacterAsset, CharacterMaterial, CharacterSummary, CharacterTexture,
    ClipTrack, DEFAULT_TARGET_HEIGHT_M, LoadOptions, LocalTrs, MAX_JOINTS, NodeRest,
    SKINNED_VERTEX_BYTES, SkinnedPrimitive, SkinnedVertex, TrackProperty,
};
pub use clip::WalkSpeedEstimate;
pub use performance::{
    Activity, CharacterAnchors, Performance, PerformanceCommand, PerformanceFrame,
    PerformanceSnapshot, WAVE_DURATION,
};
pub use rig::{HumanoidRig, HumanoidRole, RigOverrides, parse_rig_overrides};
