//! 空间查询：射线、包围盒与三角形求交。
//!
//! P2 提供最近可见表面拾取；P6 增加世界空间索引（A61）、摆放贴合支撑面（A62）
//! 与镜头近裁净空/连续路径检测（A63）。

mod clearance;
mod clip;
mod index;
mod pick;
mod ray;
mod support;
mod viewport;

pub use clearance::{ClearanceKind, ClearanceWitness, PathVerdict, check_path, pose_hits};
pub use index::{SpatialIndex, SurfaceHit};
pub use pick::{PickHit, pick_nearest, viewport_ray};
pub use ray::Ray;
pub use support::{SnapReport, SupportPlan, SupportSurface, plan_support};
pub use viewport::ViewportLayout;
