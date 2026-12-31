//! 数字人舞台：导播、灯光、渲染与演示编排。

pub mod capture;
pub mod director;
pub mod lighting;
pub mod render;

pub use director::{
    DEFAULT_FOLLOW_OFFSET_DEG, DEFAULT_ORBIT_SPEED_DEG, DirectedCamera, Director, FOV_Y_DEGREES,
    FramingMetrics, ShotSize, TrackingMode, wrap_deg,
};
pub use lighting::{
    DEFAULT_FILL_INTENSITY, DEFAULT_KEY_ANGLE_DEG, DEFAULT_KEY_AZIMUTH_DEG, DEFAULT_KEY_DISTANCE_M,
    DEFAULT_KEY_ELEVATION_DEG, LightRig, StageLighting, direction_from_spherical,
};
pub use render::{
    FRAME_UNIFORM_SIZE, GpuCharacter, GpuCharacterStats, MATERIAL_UNIFORM_SIZE,
    PALETTE_UNIFORM_SIZE, SHADOW_MAP_SIZE, SHOW_MSAA_SAMPLES, SHOW_SHADER, ShowFrameParams,
    ShowRenderStats, ShowRenderer,
};
