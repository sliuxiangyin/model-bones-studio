//! GPU-free, GUI-free domain layer.
//!
//! Owns GLB loading, the SHA skeleton, pose/skinning evaluation, face geometry
//! and weight rules, hand joints, and the headless pipeline checks. Deliberately
//! free of gpui-kit / wgpu / mediapipe / libloading so the `--check` path never
//! links the GUI or runtime stacks.
//!
//! The alias block below mirrors the old single-crate `main.rs`, so moved
//! modules keep their original `crate::pose` / `crate::skeleton` / ... paths
//! unchanged. Only the two former GPU types (`FaceFrame`, `HandLandmark`) were
//! converted to pure data modules to break the loader -> hand -> shot cycle.

pub mod annotation;
pub mod arp;
pub mod correction;
pub mod config;
pub mod face;
pub mod hand;
pub mod loader;
pub mod export;
pub mod pipeline;
pub mod project;
pub mod report;
pub mod rig;
pub mod runtime;

// Legacy aliases: preserve every `crate::X` path used by the moved files.
pub use config::BoneName;
pub use face::frame as face_frame;
pub use face::shell as face_shell;
pub use hand::landmark as hand_landmark;
pub use rig::landmarks as landmarks;
pub use rig::pose as pose;
pub use rig::skeleton as skeleton;
pub use rig::skinning as skinning;

// `crate::face::{classify, assign_bones, PartClassification, ...}` in loader.rs.
// Re-export the parts module's public items at the `face` root, matching the
// old `face/mod.rs`.
pub use face::parts::{
    assign_bones, check_pending, classify, format_pending, format_report, PendingReport,
    PartClassification, PartGeometry, PartKind, ACCEPTED_PENDING_PARTS,
};

// `crate::face_bones::{...}` and `crate::hand_bones::{...}` aliases.
pub use face::bones as face_bones;pub use hand::bones as hand_bones;
