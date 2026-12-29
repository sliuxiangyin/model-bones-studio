//! 手部 landmark 检测（运行时 FFI）。
//!
//! 随包 `mediapipe = 0.1.0` 只封装了 FaceDetector / FaceLandmarker /
//! InteractiveSegmenter，`MpHandLandmarker*` 没有 Rust 绑定。本模块用
//! libloading 直接 dlopen 随包 `libmediapipe.dll` 并绑定缺失的 hand
//! landmarker C API，供 P2-7 手指骨骼的关节定位与交叉校验使用。
//!
//! **ABI 是 v0.10.35，不是 mediapipe crate `sys` 绑定的 master 布局。**
//! 本机 DLL 导出 `MpInteractiveSegmenterCreate`（非 `...Legacy`）与
//! `MpLlm*`，是 v0.10.35 构建；实测 `LegacyCreate` 出现 0 次、`MpLlm*`
//! 出现 5 次。因此：
//! - `MpBaseOptions` 是 56 字节（没有 `file_descriptor` / `app_id` /
//!   `app_version`，`delegate` 在偏移 24 而不是 28）；
//! - v0.10.35 的 `HandLandmarkerResult` 把 `handedness` 排在
//!   `hand_landmarks` 之前（master 顺序相反）；
//! - `HandLandmarkerOptions` 没有 master 的 `result_callback_user_data`。
//!
//! 这三处与 master 头文件不同，本模块按 v0.10.35 头文件重建布局，并用
//! compile-time assert 锁死关键偏移，防止以后有人按 master 布局"修正"。

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use anyhow::{Context as _, Result, bail};
use glam::Vec3;
use libloading::Library;

use crate::runtime;

// ---- v0.10.35 ABI 常量 ----------------------------------------------------
const MP_STATUS_OK: i32 = 0;
const MP_RUNNING_MODE_IMAGE: u32 = 1;
const MP_IMAGE_FORMAT_SRGBA: u32 = 2;
const MP_DELEGATE_CPU: u32 = 0;

type MpImagePtr = *mut c_void;
type MpHandLandmarkerPtr = *mut c_void;

// ---- v0.10.35 ABI 结构体 --------------------------------------------------

/// 56 字节，无 `file_descriptor`。偏移见模块顶部注释。
#[repr(C)]
#[derive(Clone, Copy)]
struct MpBaseOptionsV35 {
    model_asset_buffer: *const c_char,
    model_asset_buffer_count: u32,
    model_asset_path: *const c_char,
    delegate: u32,
    host_environment: u32,
    host_system: u32,
    host_version: *const c_char,
    ca_bundle_path: *const c_char,
}

/// `HandLandmarkerOptions`（v0.10.35，88 字节）。
#[repr(C)]
#[derive(Clone, Copy)]
struct MpHandLandmarkerOptionsV35 {
    base_options: MpBaseOptionsV35,
    running_mode: u32,
    num_hands: c_int,
    min_hand_detection_confidence: f32,
    min_hand_presence_confidence: f32,
    min_tracking_confidence: f32,
    /// `void (*)(MpStatus, const HandLandmarkerResult*, MpImagePtr, int64_t)`.
    /// IMAGE 模式传 None。
    result_callback: Option<unsafe extern "C" fn(i32, *const MpHandLandmarkerResultV35, MpImagePtr, i64)>,
}

/// `HandLandmarkerResult`（v0.10.35，48 字节）：`handedness` 在前。
#[repr(C)]
#[derive(Clone, Copy)]
struct MpHandLandmarkerResultV35 {
    handedness: *mut MpCategories,
    handedness_count: u32,
    hand_landmarks: *mut MpNormalizedLandmarks,
    hand_landmarks_count: u32,
    hand_world_landmarks: *mut MpLandmarks,
    hand_world_landmarks_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpCategory {
    index: c_int,
    score: f32,
    category_name: *mut c_char,
    display_name: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpCategories {
    categories: *mut MpCategory,
    categories_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpNormalizedLandmark {
    x: f32,
    y: f32,
    z: f32,
    has_visibility: bool,
    visibility: f32,
    has_presence: bool,
    presence: f32,
    name: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpNormalizedLandmarks {
    landmarks: *mut MpNormalizedLandmark,
    landmarks_count: u32,
}

/// World landmark 与 normalized landmark 字节布局相同，语义是米制坐标。
#[repr(C)]
#[derive(Clone, Copy)]
struct MpLandmark {
    x: f32,
    y: f32,
    z: f32,
    has_visibility: bool,
    visibility: f32,
    has_presence: bool,
    presence: f32,
    name: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpLandmarks {
    landmarks: *mut MpLandmark,
    landmarks_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpRectF {
    left: f32,
    top: f32,
    bottom: f32,
    right: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MpImageProcessingOptions {
    has_region_of_interest: c_int,
    region_of_interest: MpRectF,
    rotation_degrees: c_int,
}

// 锁死 v0.10.35 布局。偏移按 v0.10.35 头文件逐字段核对过。
const _: () = {
    assert!(std::mem::size_of::<MpBaseOptionsV35>() == 56);
    assert!(std::mem::offset_of!(MpBaseOptionsV35, model_asset_path) == 16);
    assert!(std::mem::offset_of!(MpBaseOptionsV35, delegate) == 24);
    assert!(std::mem::size_of::<MpHandLandmarkerOptionsV35>() == 88);
    assert!(std::mem::offset_of!(MpHandLandmarkerOptionsV35, running_mode) == 56);
    assert!(std::mem::offset_of!(MpHandLandmarkerOptionsV35, num_hands) == 60);
    assert!(std::mem::offset_of!(MpHandLandmarkerOptionsV35, result_callback) == 80);
    assert!(std::mem::size_of::<MpHandLandmarkerResultV35>() == 48);
    assert!(std::mem::offset_of!(MpHandLandmarkerResultV35, handedness) == 0);
    assert!(std::mem::offset_of!(MpHandLandmarkerResultV35, hand_landmarks) == 16);
    assert!(std::mem::offset_of!(MpHandLandmarkerResultV35, hand_world_landmarks) == 32);
    assert!(std::mem::size_of::<MpNormalizedLandmark>() == 40);
    assert!(std::mem::size_of::<MpLandmark>() == 40);
    assert!(std::mem::size_of::<MpCategory>() == 24);
    assert!(std::mem::size_of::<MpCategories>() == 16);
    assert!(std::mem::size_of::<MpNormalizedLandmarks>() == 16);
    assert!(std::mem::size_of::<MpLandmarks>() == 16);
    assert!(std::mem::size_of::<MpImageProcessingOptions>() == 24);
};

// ---- 函数指针表 ------------------------------------------------------------

type FnImageCreate = unsafe extern "C" fn(
    u32,
    c_int,
    c_int,
    *const u8,
    c_int,
    *mut MpImagePtr,
    *mut *mut c_char,
) -> i32;
type FnImageFree = unsafe extern "C" fn(MpImagePtr);
type FnErrorFree = unsafe extern "C" fn(*mut c_char);
type FnHandCreate = unsafe extern "C" fn(
    *mut MpHandLandmarkerOptionsV35,
    *mut MpHandLandmarkerPtr,
    *mut *mut c_char,
) -> i32;
type FnHandDetect = unsafe extern "C" fn(
    MpHandLandmarkerPtr,
    MpImagePtr,
    *const MpImageProcessingOptions,
    *mut MpHandLandmarkerResultV35,
    *mut *mut c_char,
) -> i32;
type FnHandCloseResult = unsafe extern "C" fn(*mut MpHandLandmarkerResultV35);
type FnHandClose = unsafe extern "C" fn(MpHandLandmarkerPtr, *mut *mut c_char) -> i32;

struct HandLib {
    _library: Library,
    image_create: FnImageCreate,
    image_free: FnImageFree,
    error_free: FnErrorFree,
    create: FnHandCreate,
    detect_image: FnHandDetect,
    close_result: FnHandCloseResult,
    close: FnHandClose,
}

impl HandLib {
    /// # Safety
    /// `path` must point at a MediaPipe v0.10.35 `libmediapipe` build.
    unsafe fn load(path: &Path) -> Result<Self> {
        // SAFETY: the caller guarantees the path names the bundled native library.
        let library = unsafe { Library::new(path) }
            .with_context(|| format!("failed to dlopen {}", path.display()))?;
        // SAFETY: every symbol below is part of the v0.10.35 C API and is
        // looked up by exact name; the returned function pointers are copied,
        // so the `Symbol` borrow does not outlive `load`.
        let image_create = unsafe { *library.get::<FnImageCreate>(b"MpImageCreateFromUint8Data")? };
        let image_free = unsafe { *library.get::<FnImageFree>(b"MpImageFree")? };
        let error_free = unsafe { *library.get::<FnErrorFree>(b"MpErrorFree")? };
        let create = unsafe { *library.get::<FnHandCreate>(b"MpHandLandmarkerCreate")? };
        let detect_image = unsafe { *library.get::<FnHandDetect>(b"MpHandLandmarkerDetectImage")? };
        let close_result = unsafe { *library.get::<FnHandCloseResult>(b"MpHandLandmarkerCloseResult")? };
        let close = unsafe { *library.get::<FnHandClose>(b"MpHandLandmarkerClose")? };
        Ok(HandLib {
            _library: library,
            image_create,
            image_free,
            error_free,
            create,
            detect_image,
            close_result,
            close,
        })
    }
}

static HAND_LIB: OnceLock<HandLib> = OnceLock::new();

thread_local! {
    /// IMAGE 模式没有跟踪状态。每个线程持有一个实例，直到线程结束或显式清理。
    static DETECTOR: std::cell::RefCell<Option<(PathBuf, HandLandmarker)>> =
        const { std::cell::RefCell::new(None) };
}

/// 丢弃当前线程缓存的图像模式检测器。
///
/// CLI 这类一次性进程在返回 `main` 前调用，避免把 MediaPipe 图对象的关闭留到
/// 主线程退出时的 TLS 析构阶段（该阶段关闭可能卡住进程退出）。
pub(crate) fn clear_detector() {
    let _ = DETECTOR.try_with(|slot| {
        *slot.borrow_mut() = None;
    });
}

fn lib() -> Result<&'static HandLib> {
    if let Some(lib) = HAND_LIB.get() {
        return Ok(lib);
    }
    // SAFETY: the resolved path is the bundled MediaPipe build, or the
    // MEDIAPIPE_LIB override the developer chose explicitly.
    let loaded = unsafe { HandLib::load(&dll_path()?) }?;
    Ok(HAND_LIB.get_or_init(|| loaded))
}

fn dll_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("MEDIAPIPE_LIB") {
        return Ok(PathBuf::from(path));
    }
    runtime::resource("runtime/mediapipe/libmediapipe.dll")
}

fn take_error(lib: &HandLib, status: i32, error: *mut c_char) -> anyhow::Error {
    if error.is_null() {
        return anyhow::anyhow!("MediaPipe C API returned status {status}");
    }
    // SAFETY: `error` is the out-param of the call that just failed; it is read
    // and freed exactly once here.
    let message = unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned();
    // SAFETY: same contract as the read above.
    unsafe { (lib.error_free)(error) };
    anyhow::anyhow!("MediaPipe C API returned status {status}: {message}")
}

// ---- 领域类型 --------------------------------------------------------------

// Pure data types live in `model-core` so the domain layer's back-projection
// shares the exact same `HandLandmark` the FFI layer produces. Re-exported to
// keep `crate::hand_landmarker::{HandLandmark, HandDetection}` paths working.
pub use model_core::hand::landmark::{HandDetection, HandLandmark};

// ---- 封装 ------------------------------------------------------------------

/// 一张交给 MediaPipe 的图像，像素数据在构造时被拷贝。
struct HandImage {
    ptr: MpImagePtr,
}

impl HandImage {
    fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Self> {
        let lib = lib()?;
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            bail!(
                "RGBA buffer is {got} bytes but {width}x{height} needs {expected}",
                got = rgba.len()
            );
        }
        let mut ptr: MpImagePtr = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: `rgba` is at least `expected` bytes, which is the length we
        // declare; MediaPipe copies it before returning.
        let status = unsafe {
            (lib.image_create)(
                MP_IMAGE_FORMAT_SRGBA,
                width as c_int,
                height as c_int,
                rgba.as_ptr(),
                rgba.len() as c_int,
                &mut ptr,
                &mut error,
            )
        };
        if status != MP_STATUS_OK {
            return Err(take_error(lib, status, error));
        }
        Ok(HandImage { ptr })
    }
}

impl Drop for HandImage {
    fn drop(&mut self) {
        if let Some(lib) = HAND_LIB.get() {
            // SAFETY: `ptr` came from MpImageCreateFromUint8Data and is freed once.
            unsafe { (lib.image_free)(self.ptr) };
        }
    }
}

/// 一个 MediaPipe 手部 landmarker 任务实例。
struct HandLandmarker {
    ptr: MpHandLandmarkerPtr,
}

impl HandLandmarker {
    fn new(model: &Path, num_hands: c_int, min_confidence: f32) -> Result<Self> {
        let lib = lib()?;
        let model = CString::new(model.as_os_str().as_encoded_bytes())
            .context("model path contains a NUL byte")?;
        let options = MpHandLandmarkerOptionsV35 {
            base_options: MpBaseOptionsV35 {
                model_asset_buffer: ptr::null(),
                model_asset_buffer_count: 0,
                model_asset_path: model.as_ptr(),
                delegate: MP_DELEGATE_CPU,
                host_environment: 0,
                host_system: 0,
                host_version: ptr::null(),
                ca_bundle_path: ptr::null(),
            },
            running_mode: MP_RUNNING_MODE_IMAGE,
            num_hands,
            min_hand_detection_confidence: min_confidence,
            min_hand_presence_confidence: min_confidence,
            min_tracking_confidence: min_confidence,
            result_callback: None,
        };
        let mut landmarker: MpHandLandmarkerPtr = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: `options`/`landmarker`/`error` are valid out-params and the
        // model path CString outlives this call.
        let status = unsafe { (lib.create)(&options as *const _ as *mut _, &mut landmarker, &mut error) };
        if status != MP_STATUS_OK {
            return Err(take_error(lib, status, error));
        }
        Ok(HandLandmarker { ptr: landmarker })
    }

    fn detect(&mut self, image: &HandImage) -> Result<HandDetection> {
        let lib = lib()?;
        let processing = MpImageProcessingOptions {
            has_region_of_interest: 0,
            region_of_interest: MpRectF {
                left: 0.0,
                top: 0.0,
                bottom: 0.0,
                right: 0.0,
            },
            rotation_degrees: 0,
        };
        let mut result = MpHandLandmarkerResultV35 {
            handedness: ptr::null_mut(),
            handedness_count: 0,
            hand_landmarks: ptr::null_mut(),
            hand_landmarks_count: 0,
            hand_world_landmarks: ptr::null_mut(),
            hand_world_landmarks_count: 0,
        };
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: `result` is zeroed and `error` is a valid out-param; both are
        // read exactly once below.
        let status = unsafe {
            (lib.detect_image)(self.ptr, image.ptr, &processing, &mut result, &mut error)
        };
        if status != MP_STATUS_OK {
            return Err(take_error(lib, status, error));
        }
        let multiple = result.hand_landmarks_count > 1;
        let detection = read_result(&result);
        // SAFETY: `result` was just populated by the call above and is closed once.
        unsafe { (lib.close_result)(&mut result) };
        if multiple {
            bail!("框内有多只手，请只框选目标手");
        }
        Ok(detection)
    }
}

impl Drop for HandLandmarker {
    fn drop(&mut self) {
        if let Some(lib) = HAND_LIB.get() {
            let mut error: *mut c_char = ptr::null_mut();
            // SAFETY: `ptr` came from MpHandLandmarkerCreate and is closed once.
            unsafe { (lib.close)(self.ptr, &mut error) };
            if !error.is_null() {
                // SAFETY: `error` is the close call's out-param.
                unsafe { (lib.error_free)(error) };
            }
        }
    }
}

/// 从 C 内存拷贝出领域结果；内存仍归调用方，随后 `close_result` 释放。
fn read_result(result: &MpHandLandmarkerResultV35) -> HandDetection {
    let (handedness, handedness_score) = read_handedness(result);
    // `hand_landmarks` points at one `MpNormalizedLandmarks` per detected hand;
    // its `landmarks_count` is the per-hand landmark count (21), while
    // `result.hand_landmarks_count` is the number of hands (1).
    // `*_count` is the number of hands; a no-detection result may leave a stale
    // pointer behind, so never dereference it when the count is zero.
    let landmarks = if result.hand_landmarks_count == 0 {
        Vec::new()
    } else {
        read_normalized_landmarks(result.hand_landmarks)
    };
    let world = if result.hand_world_landmarks_count == 0 {
        Vec::new()
    } else {
        read_world_landmarks(result.hand_world_landmarks)
    };
    HandDetection {
        handedness,
        handedness_score,
        landmarks,
        world,
    }
}

fn read_handedness(result: &MpHandLandmarkerResultV35) -> (Option<String>, Option<f32>) {
    if result.handedness.is_null() || result.handedness_count == 0 {
        return (None, None);
    }
    // SAFETY: `handedness` points at `handedness_count` MpCategories values.
    let categories = unsafe { &*result.handedness };
    if categories.categories.is_null() || categories.categories_count == 0 {
        return (None, None);
    }
    // SAFETY: the first category is live for the duration of the result.
    let category = unsafe { &*categories.categories };
    let name = if category.category_name.is_null() {
        None
    } else {
        // SAFETY: `category_name` is a NUL-terminated string owned by MediaPipe.
        Some(unsafe { CStr::from_ptr(category.category_name) }.to_string_lossy().into_owned())
    };
    (name, Some(category.score))
}

fn read_normalized_landmarks(hand_landmarks: *mut MpNormalizedLandmarks) -> Vec<HandLandmark> {
    if hand_landmarks.is_null() {
        return Vec::new();
    }
    // SAFETY: `hand_landmarks` points at one `MpNormalizedLandmarks` whose
    // `landmarks_count` tells how many of its `landmarks` are valid.
    let first = unsafe { &*hand_landmarks };
    if first.landmarks.is_null() || first.landmarks_count == 0 || first.landmarks_count > 128 {
        return Vec::new();
    }
    // SAFETY: `landmarks` holds `landmarks_count` live items; the count is
    // bounded above so a stale/garbage count cannot create a huge slice.
    let slice = unsafe { std::slice::from_raw_parts(first.landmarks, first.landmarks_count as usize) };
    slice
        .iter()
        .map(|l| HandLandmark {
            x: l.x,
            y: l.y,
            z: l.z,
            visibility: l.has_visibility.then_some(l.visibility),
            presence: l.has_presence.then_some(l.presence),
        })
        .collect()
}

fn read_world_landmarks(hand_world_landmarks: *mut MpLandmarks) -> Vec<Vec3> {
    if hand_world_landmarks.is_null() {
        return Vec::new();
    }
    // SAFETY: `hand_world_landmarks` points at one `MpLandmarks` whose
    // `landmarks_count` tells how many of its `landmarks` are valid.
    let first = unsafe { &*hand_world_landmarks };
    if first.landmarks.is_null() || first.landmarks_count == 0 || first.landmarks_count > 128 {
        return Vec::new();
    }
    // SAFETY: `landmarks` holds `landmarks_count` live items; bounded count
    // protects against stale results from no-detection frames.
    let slice = unsafe { std::slice::from_raw_parts(first.landmarks, first.landmarks_count as usize) };
    slice.iter().map(|l| Vec3::new(l.x, l.y, l.z)).collect()
}

// ---- 便捷入口 --------------------------------------------------------------

/// 从 PNG 文件读图并检测。这是 `--hand-probe` 与 P2-7 关节定位共用的入口。
pub fn detect_png(path: &Path, model: &Path) -> Result<HandDetection> {
    let decoded = image::open(path)
        .with_context(|| format!("failed to decode {}", path.display()))?
        .to_rgba8();
    let (width, height) = decoded.dimensions();
    detect_rgba(width, height, &decoded.into_raw(), model)
}

/// 允许检测到第二只手以拒绝歧义框；CLI 仍按单手配置运行。
pub(super) fn detect_single(image: &image::RgbaImage, model: &Path) -> Result<HandDetection> {
    let image = HandImage::from_rgba(image.width(), image.height(), image.as_raw())?;
    // IMAGE mode has no tracking state. Each worker owns its instance until the job ends.
    DETECTOR.with_borrow_mut(|slot| {
        if slot.as_ref().is_none_or(|(path, _)| path != model) {
            *slot = Some((model.to_owned(), HandLandmarker::new(model, 2, 0.5)?));
        }
        slot.as_mut().context("手部检测器初始化失败")?.1.detect(&image)
    })
}

pub fn detect_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    model: &Path,
) -> Result<HandDetection> {
    let image = HandImage::from_rgba(width, height, rgba)?;
    let mut landmarker = HandLandmarker::new(model, 1, 0.5)?;
    landmarker.detect(&image)
}

/// 与 Python mediapipe 结果可对比的 JSON 报告（用于 FFI 一致性复测）。
pub fn format_detection(detection: &HandDetection) -> String {
    let landmarks: Vec<serde_json::Value> = detection
        .landmarks
        .iter()
        .map(|l| {
            serde_json::json!({
                "x": l.x,
                "y": l.y,
                "z": l.z,
                "visibility": l.visibility,
                "presence": l.presence,
            })
        })
        .collect();
    let world: Vec<serde_json::Value> = detection
        .world
        .iter()
        .map(|p| serde_json::json!({ "x": p.x, "y": p.y, "z": p.z }))
        .collect();
    serde_json::json!({
        "handedness": detection.handedness,
        "handedness_score": detection.handedness_score,
        "landmark_count": detection.landmarks.len(),
        "landmarks": landmarks,
        "world_landmark_count": detection.world.len(),
        "world_landmarks": world,
    })
    .to_string()
}
