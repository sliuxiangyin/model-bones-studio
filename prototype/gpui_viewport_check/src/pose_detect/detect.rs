//! Pose 检测的高层封装：把一帧 RGBA 变成人体 landmark。
//!
//! MediaPipe 的 Pose Landmarker 先验是"真实人体"，对风格化角色会误检；
//! 检测结果一律当作**候选**看待，可靠性校验在 `sanity.rs`，不合格就整组拒绝。

use std::os::raw::{c_char, c_int};
use std::path::Path;
use std::ptr;

use anyhow::{Result, bail};

use super::mediapipe_ffi as ffi;

/// 一个 landmark：归一化坐标 + 可见度 / 存在度。
#[derive(Clone, Debug)]
pub struct LandmarkPoint {
    /// 图像坐标，x / y 在 `[0,1]`。
    pub x: f32,
    pub y: f32,
    /// 相对深度，尺度与 x 相同（以髋部为参照）。
    pub z: f32,
    pub visibility: Option<f32>,
    pub presence: Option<f32>,
}

/// 一次检测的结果：一具人体的图像 landmark 与米制 world landmark。
#[derive(Clone, Debug)]
pub struct PoseDetection {
    /// 33 个归一化 landmark。
    pub landmarks: Vec<LandmarkPoint>,
    /// 33 个米制 world landmark（原点在髋中心）。
    pub world_landmarks: Vec<LandmarkPoint>,
}

/// 一张交给 MediaPipe 的图。
struct MpImage {
    ptr: ffi::ImagePtr,
}

impl MpImage {
    fn from_rgba(lib: &'static ffi::MpLib, width: u32, height: u32, rgba: &[u8]) -> Result<Self> {
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            bail!("RGBA buffer is {} bytes but {width}x{height} needs {expected}", rgba.len());
        }
        let mut ptr: ffi::ImagePtr = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: `rgba` 的生命周期覆盖本次调用，MediaPipe 会拷贝像素。
        let status = unsafe {
            (lib.image_create)(
                ffi::IMAGE_FORMAT_SRGBA,
                width as c_int,
                height as c_int,
                rgba.as_ptr(),
                rgba.len() as c_int,
                &mut ptr,
                &mut error,
            )
        };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        Ok(Self { ptr })
    }
}

impl Drop for MpImage {
    fn drop(&mut self) {
        if let Ok(lib) = ffi::lib() {
            // SAFETY: `ptr` 来自 MpImageCreateFromUint8Data，只释放一次。
            unsafe { (lib.image_free)(self.ptr) };
        }
    }
}

/// PoseLandmarker 句柄。
///
/// 只支持 VIDEO 模式：随包 DLL 不导出 `MpPoseLandmarkerDetectForImage`，
/// 单图检测也当作视频的第 0 帧喂进去，时间戳由本类保证单调递增。
pub struct PoseLandmarker {
    ptr: ffi::PoseLandmarkerPtr,
    last_timestamp_ms: i64,
}

impl PoseLandmarker {
    /// 用 `pose_landmarker_lite.task` 建一个检测器。
    pub fn new(model: &Path) -> Result<Self> {
        Self::with_confidence(model, 1, 0.5)
    }

    /// 带检测置信度与最大人体数建一个检测器。
    pub fn with_confidence(model: &Path, num_poses: c_int, min_confidence: f32) -> Result<Self> {
        let lib = ffi::lib()?;
        let model_path = ffi::cstring_path(model)?;
        let options = ffi::PoseLandmarkerOptions {
            base_options: ffi::BaseOptions::for_model_path(model_path.as_ptr()),
            running_mode: ffi::RUNNING_MODE_VIDEO,
            num_poses,
            min_pose_detection_confidence: min_confidence,
            min_pose_presence_confidence: min_confidence,
            min_tracking_confidence: min_confidence,
            output_segmentation_masks: false,
            result_callback: None,
        };
        let mut landmarker: ffi::PoseLandmarkerPtr = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: options 在调用期间有效；模型路径的 CString 也覆盖这次调用。
        let status =
            unsafe { (lib.pose_create)(&options as *const _ as *mut _, &mut landmarker, &mut error) };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        Ok(Self { ptr: landmarker, last_timestamp_ms: -1 })
    }

    /// 对一帧 RGBA 图做检测。返回的人体按置信度排序，第一条通常是主体。
    pub fn detect(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<Vec<PoseDetection>> {
        let lib = ffi::lib()?;
        let image = MpImage::from_rgba(lib, width, height, rgba)?;
        // VIDEO 模式要求时间戳严格递增。
        self.last_timestamp_ms = self.last_timestamp_ms.saturating_add(1).max(0);
        let timestamp = self.last_timestamp_ms;
        let mut result = ffi::PoseLandmarkerResult::empty();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: result / error 是合法 out-param；image 覆盖本次调用。
        let status = unsafe {
            (lib.pose_detect_video)(
                self.ptr,
                image.ptr,
                &ffi::NO_IMAGE_PROCESSING,
                timestamp,
                &mut result,
                &mut error,
            )
        };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        let count = result.pose_landmarks_count as usize;
        // SAFETY: 下面的指针在 result 生命周期内有效，拷贝后立即关闭 result。
        let (landmarks, worlds) = unsafe {
            (
                copy_normalized_sets(result.pose_landmarks, result.pose_landmarks_count),
                copy_world_sets(result.pose_world_landmarks, result.pose_world_landmarks_count),
            )
        };
        // SAFETY: result 由上面那次调用填充，只关闭一次。
        unsafe { (lib.pose_close_result)(&mut result) };
        let mut detections = Vec::with_capacity(count);
        for index in 0..count {
            detections.push(PoseDetection {
                landmarks: landmarks.get(index).cloned().unwrap_or_default(),
                world_landmarks: worlds.get(index).cloned().unwrap_or_default(),
            });
        }
        Ok(detections)
    }
}

impl Drop for PoseLandmarker {
    fn drop(&mut self) {
        if let Ok(lib) = ffi::lib() {
            let mut error: *mut c_char = ptr::null_mut();
            // SAFETY: ptr 来自 MpPoseLandmarkerCreate，只关闭一次。
            unsafe { (lib.pose_close)(self.ptr, &mut error) };
            if !error.is_null() {
                // SAFETY: error 是 close 调用的 out-param。
                unsafe { (lib.error_free)(error) };
            }
        }
    }
}

/// 拷贝 `NormalizedLandmarks` 数组。
unsafe fn copy_normalized_sets(
    sets: *mut ffi::NormalizedLandmarks,
    set_count: u32,
) -> Vec<Vec<LandmarkPoint>> {
    if sets.is_null() || set_count == 0 {
        return Vec::new();
    }
    // SAFETY: `sets` 指向 `set_count` 个活的 NormalizedLandmarks。
    let sets = unsafe { std::slice::from_raw_parts(sets, set_count as usize) };
    sets.iter()
        .map(|set| {
            if set.landmarks.is_null() || set.landmarks_count == 0 {
                return Vec::new();
            }
            // SAFETY: `landmarks` 持有 `landmarks_count` 个活元素。
            let items =
                unsafe { std::slice::from_raw_parts(set.landmarks, set.landmarks_count as usize) };
            items
                .iter()
                .map(|item| LandmarkPoint {
                    x: item.x,
                    y: item.y,
                    z: item.z,
                    visibility: item.has_visibility.then_some(item.visibility),
                    presence: item.has_presence.then_some(item.presence),
                })
                .collect()
        })
        .collect()
}

/// 拷贝 `Landmarks` 数组（world landmark）。
unsafe fn copy_world_sets(
    sets: *mut ffi::Landmarks,
    set_count: u32,
) -> Vec<Vec<LandmarkPoint>> {
    if sets.is_null() || set_count == 0 {
        return Vec::new();
    }
    // SAFETY: `sets` 指向 `set_count` 个活的 Landmarks。
    let sets = unsafe { std::slice::from_raw_parts(sets, set_count as usize) };
    sets.iter()
        .map(|set| {
            if set.landmarks.is_null() || set.landmarks_count == 0 {
                return Vec::new();
            }
            // SAFETY: `landmarks` 持有 `landmarks_count` 个活元素。
            let items =
                unsafe { std::slice::from_raw_parts(set.landmarks, set.landmarks_count as usize) };
            items
                .iter()
                .map(|item| LandmarkPoint {
                    x: item.x,
                    y: item.y,
                    z: item.z,
                    visibility: item.has_visibility.then_some(item.visibility),
                    presence: item.has_presence.then_some(item.presence),
                })
                .collect()
        })
        .collect()
}
