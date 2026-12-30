//! 渲染层：wgpu 设备、离屏目标、颜色读回、资产上传与场景绘制。
//!
//! 渲染层只读场景快照与资产数据，不改场景、不写盘；落盘与报告属于入口层。
//! 宿主只建一个设备，清屏验证与场景绘制共用它。

mod device;
mod gpu_asset;
mod offscreen;
mod pipeline;
mod readback;
mod scene_render;

pub use device::{BackendInfo, GpuContext, create_context};
pub use gpu_asset::{GpuAsset, GpuPrimitive, GpuResourceStats, GpuTexture, upload_asset};
pub use offscreen::{
    CLEAR_COLOR, Frame, ROW_ALIGNMENT, TARGET_FORMAT, padded_bytes_per_row, render_clear,
    strip_row_padding, validate_size,
};
pub use pipeline::{DEPTH_FORMAT, ScenePipeline};
pub use readback::Readback;
pub use scene_render::{LoadedAsset, RenderOptions, RenderStats, SceneResources, render_scene};
