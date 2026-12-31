//! 场景层：稳定 ID、变换、层级、包围盒与只读快照。不依赖 GPU、文件与时钟。

mod bounds;
mod ids;
mod instance;
mod lighting;
mod query;
mod scene;
mod transform;

#[cfg(test)]
mod tests;

pub use bounds::Aabb;
pub use ids::{AssetId, InstanceId};
pub use instance::{Instance, InstanceSnapshot, SceneSnapshot, group, instance};
pub use lighting::{
    DaylightDesc, DaylightPreset, EnvLayer, EnvironmentDesc, IgnoredEntry, LightDesc, LightKind,
    LightingConfig, ShadowBiasMode, Tonemap, find_editable_light, interpret, interpret_environment,
    interpret_light,
};
pub use scene::{Scene, unit_bounds};
pub use transform::{Transform, try_inverse};
