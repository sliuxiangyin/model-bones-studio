//! Structured per-frame output. One `FrameResult` is the guidance signal a
//! downstream model receives per captured frame (JSON-serializable as NDJSON).

use serde::{Deserialize, Serialize};

/// A normalized image landmark. `x`/`y` are in `[0, 1]` relative to frame
/// size; `z` is the model's relative depth (smaller = closer to camera).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandmarkPoint {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presence: Option<f32>,
}

/// A metric world landmark (meters), origin near the body/face/hand center
/// depending on the task.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldPoint {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// 33 body landmarks (normalized) + 33 world landmarks from the pose model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoseDetection {
    pub landmarks: Vec<LandmarkPoint>,
    pub world_landmarks: Vec<WorldPoint>,
}

/// One hand: 21 normalized landmarks + 21 world landmarks, with handedness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandDetection {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handedness: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handedness_score: Option<f32>,
    pub landmarks: Vec<LandmarkPoint>,
    pub world_landmarks: Vec<WorldPoint>,
}

/// One expression blendshape channel (e.g. `eyeBlinkLeft`, `jawOpen`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blendshape {
    pub index: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub score: f32,
}

/// One face: dense landmarks (478 with iris) + expression blendshapes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaceDetection {
    pub landmarks: Vec<LandmarkPoint>,
    pub blendshapes: Vec<Blendshape>,
}

/// Everything detected in one frame.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameResult {
    /// Monotonic capture timestamp in milliseconds.
    pub timestamp_ms: i64,
    pub width: u32,
    pub height: u32,
    pub poses: Vec<PoseDetection>,
    pub hands: Vec<HandDetection>,
    pub faces: Vec<FaceDetection>,
}
