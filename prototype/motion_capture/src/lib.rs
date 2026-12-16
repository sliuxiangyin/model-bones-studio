//! Real-time human motion and facial-expression capture built on MediaPipe Tasks.
//!
//! This crate is independent of `gpui_viewport_check`: it owns its own native
//! runtime copy (`runtime/`), models and build output. It performs no rendering;
//! every processed frame becomes a structured [`schema::FrameResult`] (body
//! pose, hand landmarks, face landmarks + expression blendshapes) that can be
//! serialized as one JSON line per frame and consumed by downstream models.

pub mod camera;
pub mod detector;
pub mod ffi;
pub mod resource;
pub mod schema;
#[cfg(all(windows, feature = "camera"))]
pub mod view;

pub use detector::{Detector, DetectorConfig};
pub use schema::FrameResult;
