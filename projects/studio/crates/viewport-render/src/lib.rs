//! Rendering layer: GLB upload, WGPU backend, depth-tested overlay and the
//! render thread. `backend` owns GPU resources, `overlay` draws CPU overlays,
//! `service` runs the backend off the UI thread, and `camera` holds the shared
//! projection so overlays and picking cannot disagree.
//!
//! Depends only on `model-core` — no gpui-kit — so the same renderer can be
//! hosted by the current GPUI surface or a standalone wgpu child window.

pub mod backend;
pub mod camera;
pub mod gizmo;
pub mod overlay;
pub mod service;

pub use backend::{GpuContext, MAX_PICK_POINTS, PickAnswer, SurfaceHost};
pub use camera::{
    CameraState, ShadingMode, compute_view, compute_view_projection, compute_view_projection_aspect,
    project_to_screen, project_to_screen_size,
};
pub use gizmo::{
    GIZMO_BOX_REF_PX, GIZMO_HIT_RADIUS_PX, ViewGizmoState, gizmo_panel_center, gizmo_panel_rect,
    gizmo_panel_scale, view_gizmo_axes, view_gizmo_axis_hit_aspect, view_gizmo_hit,
    view_gizmo_hit_aspect,
};
pub use backend::{
    ANNOTATION_FLASH_DURATION, ANNOTATION_FLASH_PULSES, AnnotationFlash, AnnotationOverlayState,
    annotation_flash_pulse,
};
pub use service::{FaceSnapMesh, FrameMessage, PickRequest, RenderCommand, SharedRig, SharedRigHandle, SurfaceBridge, spawn_renderer};
pub use service::{BrushAnswer, BrushAnswerKind, BrushCursor, BrushRequest, BrushRequestKind, BrushStroke, WeightBrush};

// Domain aliases: moved to model-core, re-exported at this crate root so the
// renderer's original `crate::pose` / `crate::skeleton` / ... paths still work.
pub use model_core::config;
pub use model_core::landmarks;
pub use model_core::loader;
pub use model_core::pipeline;
pub use model_core::pose;
pub use model_core::report;
pub use model_core::runtime;
pub use model_core::skeleton;
pub use model_core::skinning;
