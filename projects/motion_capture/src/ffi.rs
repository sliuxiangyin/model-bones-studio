//! Hand-written FFI bindings to the MediaPipe Tasks C API, pinned to the
//! bundled v0.10.35 build.
//!
//! Layouts mirror the v0.10.35 headers:
//! - `mediapipe/tasks/c/core/base_options.h`
//! - `mediapipe/tasks/c/vision/core/image.h` / `image_processing_options.h`
//! - `mediapipe/tasks/c/vision/{pose,face,hand}_landmarker/*.h`
//! - `mediapipe/tasks/c/components/containers/{landmark,category,rect}.h`
//!
//! The bundled DLL is loaded with `dlopen` on first use (no import library).
//! Compile-time assertions pin every struct size that crosses the ABI.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use anyhow::{Context as _, Result};
use libloading::Library;

use crate::resource;

pub const STATUS_OK: i32 = 0;
pub const RUNNING_MODE_VIDEO: u32 = 2;
pub const IMAGE_FORMAT_SRGBA: u32 = 2;
pub const DELEGATE_CPU: u32 = 0;

pub type ImagePtr = *mut c_void;
pub type PoseLandmarkerPtr = *mut c_void;
pub type FaceLandmarkerPtr = *mut c_void;
pub type HandLandmarkerPtr = *mut c_void;

// ---- shared C structs -------------------------------------------------------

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

/// "Full frame, no rotation" processing options.
pub const NO_IMAGE_PROCESSING: ImageProcessingOptions = ImageProcessingOptions {
    has_region_of_interest: 0,
    region_of_interest: RectF { left: 0.0, top: 0.0, bottom: 0.0, right: 0.0 },
    rotation_degrees: 0,
};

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

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NormalizedLandmarks {
    pub landmarks: *mut NormalizedLandmark,
    pub landmarks_count: u32,
}

/// World landmark: identical byte layout to [`NormalizedLandmark`], metric units.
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
pub struct Landmarks {
    pub landmarks: *mut Landmark,
    pub landmarks_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Category {
    pub index: c_int,
    pub score: f32,
    pub category_name: *mut c_char,
    pub display_name: *mut c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Categories {
    pub categories: *mut Category,
    pub categories_count: u32,
}

// ---- pose landmarker --------------------------------------------------------

pub type PoseResultCallback =
    Option<unsafe extern "C" fn(i32, *const PoseLandmarkerResult, ImagePtr, i64)>;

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
    pub result_callback: PoseResultCallback,
}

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

// ---- face landmarker --------------------------------------------------------

pub type FaceResultCallback =
    Option<unsafe extern "C" fn(i32, *const FaceLandmarkerResult, ImagePtr, i64)>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FaceLandmarkerOptions {
    pub base_options: BaseOptions,
    pub running_mode: u32,
    pub num_faces: c_int,
    pub min_face_detection_confidence: f32,
    pub min_face_presence_confidence: f32,
    pub min_tracking_confidence: f32,
    pub output_face_blendshapes: bool,
    pub output_facial_transformation_matrixes: bool,
    pub result_callback: FaceResultCallback,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FaceLandmarkerResult {
    pub face_landmarks: *mut NormalizedLandmarks,
    pub face_landmarks_count: u32,
    pub face_blendshapes: *mut Categories,
    pub face_blendshapes_count: u32,
    /// `struct Matrix*`; not read here (transformation matrices are disabled).
    pub facial_transformation_matrixes: *mut c_void,
    pub facial_transformation_matrixes_count: u32,
}

impl FaceLandmarkerResult {
    pub fn empty() -> Self {
        Self {
            face_landmarks: ptr::null_mut(),
            face_landmarks_count: 0,
            face_blendshapes: ptr::null_mut(),
            face_blendshapes_count: 0,
            facial_transformation_matrixes: ptr::null_mut(),
            facial_transformation_matrixes_count: 0,
        }
    }
}

// ---- hand landmarker --------------------------------------------------------

pub type HandResultCallback =
    Option<unsafe extern "C" fn(i32, *const HandLandmarkerResult, ImagePtr, i64)>;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HandLandmarkerOptions {
    pub base_options: BaseOptions,
    pub running_mode: u32,
    pub num_hands: c_int,
    pub min_hand_detection_confidence: f32,
    pub min_hand_presence_confidence: f32,
    pub min_tracking_confidence: f32,
    pub result_callback: HandResultCallback,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HandLandmarkerResult {
    pub handedness: *mut Categories,
    pub handedness_count: u32,
    pub hand_landmarks: *mut NormalizedLandmarks,
    pub hand_landmarks_count: u32,
    pub hand_world_landmarks: *mut Landmarks,
    pub hand_world_landmarks_count: u32,
}

impl HandLandmarkerResult {
    pub fn empty() -> Self {
        Self {
            handedness: ptr::null_mut(),
            handedness_count: 0,
            hand_landmarks: ptr::null_mut(),
            hand_landmarks_count: 0,
            hand_world_landmarks: ptr::null_mut(),
            hand_world_landmarks_count: 0,
        }
    }
}

// ---- ABI layout guards (v0.10.35) ------------------------------------------

const _: () = {
    assert!(std::mem::size_of::<BaseOptions>() == 56);
    assert!(std::mem::offset_of!(BaseOptions, delegate) == 24);
    assert!(std::mem::size_of::<ImageProcessingOptions>() == 24);
    assert!(std::mem::size_of::<NormalizedLandmark>() == 40);
    assert!(std::mem::size_of::<Landmark>() == 40);
    assert!(std::mem::size_of::<NormalizedLandmarks>() == 16);
    assert!(std::mem::size_of::<Landmarks>() == 16);
    assert!(std::mem::size_of::<Category>() == 24);
    assert!(std::mem::size_of::<Categories>() == 16);
    // All three options structs are 88 bytes in v0.10.35.
    assert!(std::mem::size_of::<PoseLandmarkerOptions>() == 88);
    assert!(std::mem::size_of::<FaceLandmarkerOptions>() == 88);
    assert!(std::mem::size_of::<HandLandmarkerOptions>() == 88);
    assert!(std::mem::size_of::<PoseLandmarkerResult>() == 48);
    assert!(std::mem::size_of::<FaceLandmarkerResult>() == 48);
    assert!(std::mem::size_of::<HandLandmarkerResult>() == 48);
};

// ---- dynamic library --------------------------------------------------------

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

type FnFaceCreate = unsafe extern "C" fn(
    *mut FaceLandmarkerOptions,
    *mut FaceLandmarkerPtr,
    *mut *mut c_char,
) -> i32;
type FnFaceDetectVideo = unsafe extern "C" fn(
    FaceLandmarkerPtr,
    ImagePtr,
    *const ImageProcessingOptions,
    i64,
    *mut FaceLandmarkerResult,
    *mut *mut c_char,
) -> i32;
type FnFaceCloseResult = unsafe extern "C" fn(*mut FaceLandmarkerResult);
type FnFaceClose = unsafe extern "C" fn(FaceLandmarkerPtr, *mut *mut c_char) -> i32;

type FnHandCreate = unsafe extern "C" fn(
    *mut HandLandmarkerOptions,
    *mut HandLandmarkerPtr,
    *mut *mut c_char,
) -> i32;
type FnHandDetectVideo = unsafe extern "C" fn(
    HandLandmarkerPtr,
    ImagePtr,
    *const ImageProcessingOptions,
    i64,
    *mut HandLandmarkerResult,
    *mut *mut c_char,
) -> i32;
type FnHandCloseResult = unsafe extern "C" fn(*mut HandLandmarkerResult);
type FnHandClose = unsafe extern "C" fn(HandLandmarkerPtr, *mut *mut c_char) -> i32;

pub struct MpLib {
    _library: Library,
    pub image_create: FnImageCreate,
    pub image_free: FnImageFree,
    pub error_free: FnErrorFree,
    pub pose_create: FnPoseCreate,
    pub pose_detect_video: FnPoseDetectVideo,
    pub pose_close_result: FnPoseCloseResult,
    pub pose_close: FnPoseClose,
    pub face_create: FnFaceCreate,
    pub face_detect_video: FnFaceDetectVideo,
    pub face_close_result: FnFaceCloseResult,
    pub face_close: FnFaceClose,
    pub hand_create: FnHandCreate,
    pub hand_detect_video: FnHandDetectVideo,
    pub hand_close_result: FnHandCloseResult,
    pub hand_close: FnHandClose,
}

impl MpLib {
    /// # Safety
    /// `path` must point at a MediaPipe v0.10.35 `libmediapipe` build.
    unsafe fn load(path: &Path) -> Result<Self> {
        // SAFETY: the caller guarantees the path names the bundled native library.
        let library = unsafe { Library::new(path) }
            .with_context(|| format!("failed to dlopen {}", path.display()))?;
        // SAFETY: every symbol below is exported by the v0.10.35 C API and is
        // looked up by exact name; function pointers are copied out, so no
        // `Symbol` borrow outlives this function.
        unsafe {
            Ok(Self {
                image_create: *library.get::<FnImageCreate>(b"MpImageCreateFromUint8Data")?,
                image_free: *library.get::<FnImageFree>(b"MpImageFree")?,
                error_free: *library.get::<FnErrorFree>(b"MpErrorFree")?,
                pose_create: *library.get::<FnPoseCreate>(b"MpPoseLandmarkerCreate")?,
                pose_detect_video: *library.get::<FnPoseDetectVideo>(b"MpPoseLandmarkerDetectForVideo")?,
                pose_close_result: *library.get::<FnPoseCloseResult>(b"MpPoseLandmarkerCloseResult")?,
                pose_close: *library.get::<FnPoseClose>(b"MpPoseLandmarkerClose")?,
                face_create: *library.get::<FnFaceCreate>(b"MpFaceLandmarkerCreate")?,
                face_detect_video: *library.get::<FnFaceDetectVideo>(b"MpFaceLandmarkerDetectForVideo")?,
                face_close_result: *library.get::<FnFaceCloseResult>(b"MpFaceLandmarkerCloseResult")?,
                face_close: *library.get::<FnFaceClose>(b"MpFaceLandmarkerClose")?,
                hand_create: *library.get::<FnHandCreate>(b"MpHandLandmarkerCreate")?,
                hand_detect_video: *library.get::<FnHandDetectVideo>(b"MpHandLandmarkerDetectForVideo")?,
                hand_close_result: *library.get::<FnHandCloseResult>(b"MpHandLandmarkerCloseResult")?,
                hand_close: *library.get::<FnHandClose>(b"MpHandLandmarkerClose")?,
                _library: library,
            })
        }
    }
}

static MP_LIB: OnceLock<MpLib> = OnceLock::new();

/// Load (once) and return the MediaPipe native library.
pub fn lib() -> Result<&'static MpLib> {
    if let Some(lib) = MP_LIB.get() {
        return Ok(lib);
    }
    let path: PathBuf = resource::mediapipe_dll()?;
    // SAFETY: the resolved file is the bundled MediaPipe build, or an explicit
    // `MEDIAPIPE_LIB` override chosen by the caller.
    let loaded = unsafe { MpLib::load(&path)? };
    Ok(MP_LIB.get_or_init(|| loaded))
}

/// Convert a non-OK status + MediaPipe error string into an `anyhow` error.
pub fn take_error(lib: &MpLib, status: i32, error: *mut c_char) -> anyhow::Error {
    if error.is_null() {
        return anyhow::anyhow!("MediaPipe C API returned status {status}");
    }
    // SAFETY: `error` is the out-param of the call that just failed.
    let message = unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned();
    // SAFETY: same contract; freed exactly once here.
    unsafe { (lib.error_free)(error) };
    anyhow::anyhow!("MediaPipe C API returned status {status}: {message}")
}

/// Build a NUL-terminated model path for [`BaseOptions`].
pub fn cstring_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_encoded_bytes()).context("model path contains a NUL byte")
}
