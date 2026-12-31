//! 渲染层：wgpu 设备、离屏目标、颜色读回、资产上传与场景绘制。
//!
//! 渲染层只读场景快照与资产数据，不改场景、不写盘；落盘与报告属于入口层。
//! 宿主只建一个设备，清屏验证与场景绘制共用它。
//!
//! 两条绘制路径并存：P1 的无光照管线与 P4 的光照路径（lit）。宿主只拿
//! `ScenePipeline` 与 `SceneResources`，由 `RenderOptions` 决定走哪一条。

mod device;
mod gpu_asset;
mod lit;
mod offscreen;
mod pipeline;
mod readback;
mod resources;
mod scene_render;

pub use device::{BackendInfo, GpuContext, create_context};
pub use gpu_asset::{GpuAsset, GpuPrimitive, GpuResourceStats, GpuTexture, upload_asset};
pub use lit::{
    LitPipelines, LitStats, POINT_SHADOW_SIZE, POINT_SHADOW_SLOTS, SAMPLE_COUNTS, SHADOW_MAP_SIZE,
    SHADOW_MAP_SLOTS,
};
pub use offscreen::{
    CLEAR_COLOR, Frame, ROW_ALIGNMENT, TARGET_FORMAT, compose_frame_in_rect, padded_bytes_per_row,
    render_clear, strip_row_padding, validate_size,
};
pub use pipeline::{DEPTH_FORMAT, ScenePipeline};
pub use readback::Readback;
pub use resources::{AssetSyncReport, GpuEnvironmentEntry, LoadedAsset, SceneResources};
pub use scene_render::{
    LETTERBOX_COLOR, RenderOptions, RenderStats, render_scene, render_scene_in_viewport,
};
