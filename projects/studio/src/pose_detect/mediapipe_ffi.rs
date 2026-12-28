//! MediaPipe Pose Landmarker 的运行时 FFI（v0.10.35 ABI）。
//!
//! 随包 `mediapipe = 0.1.0` 只封装了 FaceDetector / FaceLandmarker /
//! InteractiveSegmenter，没有 PoseLandmarker 绑定；手部同样是手写的
//! (`crate::hand::landmarker`)。本模块按 v0.10.35 头文件重建 PoseLandmarker
//! 的 C API 布局，并用 compile-time assert 锁死关键偏移。
//!
//! **本 DLL 不导出 `MpPoseLandmarkerDetectForImage`**（实测导出表里只有
//! Create / DetectForVideo / Close），所以只能走 VIDEO 模式，并用单调递增的
//! 时间戳。因此单张图检测也要当成"视频的第 0 帧"来喂。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use anyhow::{Context as _, Result};
use libloading::Library;

use crate::runtime;

pub const STATUS_OK: i32 = 0;
/// VIDEO 模式：单图检测也走这一条路，因为 DLL 没有导出 DetectForImage。
pub const RUNNING_MODE_VIDEO: u32 = 2;
pub const IMAGE_FORMAT_SRGBA: u32 = 2;
pub const DELEGATE_CPU: u32 = 0;

pub type ImagePtr = *mut c_void;
pub type PoseLandmarkerPtr = *mut c_void;

// ---- 共享 C 结构体 ---------------------------------------------------------

/// 56 字节，无 `file_descriptor`；`delegate` 在偏移 24。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BaseOptions {
    pub model_asset_buffer: *const c_char,
    pub model_asset_buffer_count: u32,
    pub model_asset_path: *const c_char,
    pub delegate: u32,
    pub host_environment: u32,
    pub host_system: u32,
    pub host_version: *const c_char,
    pub ca_bundle_path: *const c_char,
}

impl BaseOptions {
    pub fn for_model_path(model_path: *const c_char) -> Self {
        Self {
            model_asset_buffer: ptr::null(),
            model_asset_buffer_count: 0,
            model_asset_path: model_path,
            delegate: DELEGATE_CPU,
            host_environment: 0,
            host_system: 0,
            host_version: ptr::null(),
            ca_bundle_path: ptr::null(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub bottom: f32,
    pub right: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ImageProcessingOptions {
    pub has_region_of_interest: c_int,
    pub region_of_interest: RectF,
    pub rotation_degrees: c_int,
}

/// 全画面、无旋转。
pub const NO_IMAGE_PROCESSING: ImageProcessingOptions = ImageProcessingOptions {
    has_region_of_interest: 0,
    region_of_interest: RectF { left: 0.0, top: 0.0, bottom: 0.0, right: 0.0 },
    rotation_degrees: 0,
};

/// 归一化 landmark：x / y 是 `[0,1]` 的图像坐标，z 与 x 同尺度。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NormalizedLandmark {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub has_visibility: bool,
    pub visibility: f32,
    pub has_presence: bool,
    pub presence: f32,
    pub name: *mut c_char,
}

/// World landmark：字节布局相同，语义是米制坐标。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Landmark {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub has_visibility: bool,
    pub visibility: f32,
    pub has_presence: bool,
    pub presence: f32,
    pub name: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NormalizedLandmarks {
    pub landmarks: *mut NormalizedLandmark,
    pub landmarks_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Landmarks {
    pub landmarks: *mut Landmark,
    pub landmarks_count: u32,
}

/// `PoseLandmarkerOptions`（v0.10.35，88 字节）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PoseLandmarkerOptions {
    pub base_options: BaseOptions,
    pub running_mode: u32,
    pub num_poses: c_int,
    pub min_pose_detection_confidence: f32,
    pub min_pose_presence_confidence: f32,
    pub min_tracking_confidence: f32,
    pub output_segmentation_masks: bool,
    pub result_callback: Option<
        unsafe extern "C" fn(i32, *const PoseLandmarkerResult, ImagePtr, i64),
    >,
}

/// `PoseLandmarkerResult`（v0.10.35，48 字节）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PoseLandmarkerResult {
    pub segmentation_masks: *mut ImagePtr,
    pub segmentation_masks_count: u32,
    pub pose_landmarks: *mut NormalizedLandmarks,
    pub pose_landmarks_count: u32,
    pub pose_world_landmarks: *mut Landmarks,
    pub pose_world_landmarks_count: u32,
}

impl PoseLandmarkerResult {
    pub fn empty() -> Self {
        Self {
            segmentation_masks: ptr::null_mut(),
            segmentation_masks_count: 0,
            pose_landmarks: ptr::null_mut(),
            pose_landmarks_count: 0,
            pose_world_landmarks: ptr::null_mut(),
            pose_world_landmarks_count: 0,
        }
    }
}

// 锁死 v0.10.35 布局。偏移按 v0.10.35 头文件逐字段核对过。
const _: () = {
    assert!(std::mem::size_of::<BaseOptions>() == 56);
    assert!(std::mem::offset_of!(BaseOptions, delegate) == 24);
    assert!(std::mem::size_of::<ImageProcessingOptions>() == 24);
    assert!(std::mem::size_of::<NormalizedLandmark>() == 40);
    assert!(std::mem::size_of::<Landmark>() == 40);
    assert!(std::mem::size_of::<NormalizedLandmarks>() == 16);
    assert!(std::mem::size_of::<Landmarks>() == 16);
    assert!(std::mem::size_of::<PoseLandmarkerOptions>() == 88);
    assert!(std::mem::size_of::<PoseLandmarkerResult>() == 48);
};

// ---- 动态库 ----------------------------------------------------------------

type FnImageCreate = unsafe extern "C" fn(
    u32,
    c_int,
    c_int,
    *const u8,
    c_int,
    *mut ImagePtr,
    *mut *mut c_char,
) -> i32;
type FnImageFree = unsafe extern "C" fn(ImagePtr);
type FnErrorFree = unsafe extern "C" fn(*mut c_char);

type FnPoseCreate = unsafe extern "C" fn(
    *mut PoseLandmarkerOptions,
    *mut PoseLandmarkerPtr,
    *mut *mut c_char,
) -> i32;
type FnPoseDetectVideo = unsafe extern "C" fn(
    PoseLandmarkerPtr,
    ImagePtr,
    *const ImageProcessingOptions,
    i64,
    *mut PoseLandmarkerResult,
    *mut *mut c_char,
) -> i32;
type FnPoseCloseResult = unsafe extern "C" fn(*mut PoseLandmarkerResult);
type FnPoseClose = unsafe extern "C" fn(PoseLandmarkerPtr, *mut *mut c_char) -> i32;

pub struct MpLib {
    _library: Library,
    pub image_create: FnImageCreate,
    pub image_free: FnImageFree,
    pub error_free: FnErrorFree,
    pub pose_create: FnPoseCreate,
    pub pose_detect_video: FnPoseDetectVideo,
    pub pose_close_result: FnPoseCloseResult,
    pub pose_close: FnPoseClose,
}

impl MpLib {
    /// # Safety
    /// `path` 必须指向 MediaPipe v0.10.35 的 `libmediapipe` 构建。
    unsafe fn load(path: &Path) -> Result<Self> {
        // SAFETY: 调用方保证路径指向随包的原生库。
        let library = unsafe { Library::new(path) }
            .with_context(|| format!("failed to dlopen {}", path.display()))?;
        // SAFETY: 下面每个符号都由 v0.10.35 C API 导出，按精确名字查找；
        // 函数指针被拷贝出来，没有 `Symbol` 借用活过本函数。
        unsafe {
            Ok(Self {
                image_create: *library.get::<FnImageCreate>(b"MpImageCreateFromUint8Data")?,
                image_free: *library.get::<FnImageFree>(b"MpImageFree")?,
                error_free: *library.get::<FnErrorFree>(b"MpErrorFree")?,
                pose_create: *library.get::<FnPoseCreate>(b"MpPoseLandmarkerCreate")?,
                pose_detect_video: *library
                    .get::<FnPoseDetectVideo>(b"MpPoseLandmarkerDetectForVideo")?,
                pose_close_result: *library.get::<FnPoseCloseResult>(b"MpPoseLandmarkerCloseResult")?,
                pose_close: *library.get::<FnPoseClose>(b"MpPoseLandmarkerClose")?,
                _library: library,
            })
        }
    }
}

static MP_LIB: OnceLock<MpLib> = OnceLock::new();

/// 加载（只一次）并返回 MediaPipe 原生库。
pub fn lib() -> Result<&'static MpLib> {
    if let Some(lib) = MP_LIB.get() {
        return Ok(lib);
    }
    let path = dll_path()?;
    // SAFETY: 解析出的文件是随包的 MediaPipe 构建，或调用方显式指定的覆盖路径。
    let loaded = unsafe { MpLib::load(&path)? };
    Ok(MP_LIB.get_or_init(|| loaded))
}

fn dll_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("MEDIAPIPE_LIB") {
        return Ok(PathBuf::from(path));
    }
    runtime::resource("runtime/mediapipe/libmediapipe.dll")
}

/// 把非 OK 状态码与 MediaPipe 的错误串转成 `anyhow` 错误。
pub fn take_error(lib: &MpLib, status: i32, error: *mut c_char) -> anyhow::Error {
    if error.is_null() {
        return anyhow::anyhow!("MediaPipe C API returned status {status}");
    }
    // SAFETY: `error` 是刚刚失败那次调用的 out-param。
    let message = unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned();
    // SAFETY: 同上，恰好在这里释放一次。
    unsafe { (lib.error_free)(error) };
    anyhow::anyhow!("MediaPipe C API returned status {status}: {message}")
}

/// 构造给 `BaseOptions` 用的 NUL 结尾模型路径。
pub fn cstring_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_encoded_bytes()).context("model path contains a NUL byte")
}
