//! 场景层：稳定 ID、变换、层级、包围盒与只读快照。不依赖 GPU、文件与时钟。

mod bounds;
mod scene;
mod transform;

pub use bounds::Aabb;
pub use scene::{
    AssetId, Instance, InstanceId, InstanceSnapshot, Scene, SceneSnapshot, instance, unit_bounds,
};
pub use transform::Transform;
