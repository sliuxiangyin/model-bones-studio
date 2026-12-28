//! SHA Skeleton draft rig generation and structure checks (P1-1).
//!
//! Frozen naming/hierarchy/axis rules live in `规范/SHA-V1-骨架约定.md`.
//! Split into `types`, `specs`, `generate`, `checks` and `compare`;
//! public items are re-exported so existing `crate::skeleton::X` paths work.

mod checks;
mod compare;
mod generate;
mod specs;
mod types;

pub use checks::*;
pub use compare::*;
pub use generate::*;
pub use specs::finger_bone_segments;
pub use types::*;

