#[cfg(test)]
mod annotation_tests;
mod app;
mod cli;
mod face;
mod glb_info;
mod hand;
mod pose_detect;
mod regen;
mod ui;

// WGPU renderer moved to `viewport-render`. Re-export as `render` so every
// `crate::render::*` path in the GUI host keeps resolving unchanged.
pub use viewport_render as render;

// Domain layer moved to `model-core`. Re-export at the crate root so every
// existing `crate::config` / `crate::loader` / `crate::pose` / ... path inside
// the GPU + GUI host keeps resolving unchanged.
pub use model_core::annotation;
pub use model_core::config;
pub use model_core::loader;
pub use model_core::pipeline;
pub use model_core::project;
pub use model_core::report;
pub use model_core::runtime;

// Backward-compatible module aliases: existing `crate::face_annotate::X`,
// `crate::skeleton::X`, etc. paths keep resolving after the domain regrouping.
pub use face::annotate as face_annotate;
pub use face::annotation_overlay as face_annotation_overlay;
pub use face::pose as face_pose;
pub use face::shot as face_shot;
pub use hand::bake as hand_bake;
pub use hand::landmarker as hand_landmarker;
// Pure domain types now come from core; host-only modules stay local.
pub use model_core::face::bones as face_bones;
pub use model_core::face::faceit as faceit_landmarks;
pub use model_core::face::shell as face_shell;
pub use model_core::hand::bones as hand_bones;
pub use model_core::rig::landmarks;
pub use model_core::rig::pose;
pub use model_core::rig::skeleton;
pub use model_core::rig::skinning;

fn main() {
    cli::run();
    // 主线程退出时 Rust 运行时会执行 thread_local 析构；在这一阶段关闭手部
    // MediaPipe 检测器会卡住进程退出，所以在返回前先显式清理。
    crate::hand::landmarker::clear_detector();
}
