//! 人体姿态检测：MediaPipe Pose FFI、离屏取景、候选点映射与合理性校验。
//!
//! 名字不叫 `pose` 是因为 crate 根已经有 `pub use model_core::rig::pose;`
//! （骨架姿态模块），同名会冲突。

pub mod arp_rig;
pub mod arp_rig_cli;
mod arp_rig_dump;
pub mod arp_e2e;
mod arp_e2e_report;
mod arp_rig_media;
#[cfg(test)]
mod arp_rig_tests;
pub mod auto;
pub mod backproject;
pub mod candidates;
pub mod detect;
pub mod face;
pub mod mapping;
pub mod mediapipe_ffi;
pub mod pipeline;
pub mod sanity;
pub mod shot;
