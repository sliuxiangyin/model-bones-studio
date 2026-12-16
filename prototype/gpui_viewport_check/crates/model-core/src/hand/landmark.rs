//! Pure landmark data types shared between the MediaPipe FFI layer (GPU host)
//! and the domain layer. Kept in core so `hand::bones` can back-project 2D
//! points without depending on `libloading` or the native C API.

use glam::Vec3;

/// 一个 normalized landmark：`x`/`y` 归一化到图像，`z` 是模型深度（非图像坐标）。
#[derive(Debug, Clone, Copy)]
pub struct HandLandmark {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub visibility: Option<f32>,
    pub presence: Option<f32>,
}

/// 一次单张图片的手部检测结果。
#[derive(Debug, Clone)]
pub struct HandDetection {
    /// `Left` / `Right`（与模型侧别一致，本模型实测无需对调）。
    pub handedness: Option<String>,
    pub handedness_score: Option<f32>,
    /// 21 个 normalized landmarks。
    pub landmarks: Vec<HandLandmark>,
    /// 21 个 world landmarks（米制，原点在手腕附近）。
    pub world: Vec<Vec3>,
}
