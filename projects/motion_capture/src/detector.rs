//! Safe wrappers around the Pose / Face / Hand landmarker tasks and the
//! multi-task [`Detector`] that turns one RGBA frame into a [`FrameResult`].
//!
//! All tasks run in MediaPipe VIDEO mode with a shared, strictly increasing
//! millisecond timestamp so temporal tracking stays active across frames.

use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::path::{Path, PathBuf};
use std::ptr;

use anyhow::{bail, Context as _, Result};

use crate::ffi::{self, Categories, Landmark, Landmarks, MpLib, NormalizedLandmark, NormalizedLandmarks};
use crate::resource;
use crate::schema::{
    Blendshape, FaceDetection, FrameResult, HandDetection, LandmarkPoint, PoseDetection, WorldPoint,
};

/// Which tasks to run and which model files to load.
#[derive(Debug, Clone)]
pub struct DetectorConfig {
    pub pose_model: PathBuf,
    pub face_model: PathBuf,
    pub hand_model: PathBuf,
    pub enable_pose: bool,
    pub enable_hands: bool,
    pub enable_faces: bool,
    pub num_poses: c_int,
    pub num_hands: c_int,
    pub num_faces: c_int,
    pub min_confidence: f32,
}

impl DetectorConfig {
    /// Defaults pointing at the models bundled in `runtime/models/`.
    pub fn from_bundled_models() -> Result<Self> {
        Ok(Self {
            pose_model: resource::model("pose_landmarker_lite.task")?,
            face_model: resource::model("face_landmarker.task")?,
            hand_model: resource::model("hand_landmarker.task")?,
            enable_pose: true,
            enable_hands: true,
            enable_faces: true,
            num_poses: 1,
            num_hands: 2,
            num_faces: 1,
            min_confidence: 0.5,
        })
    }
}

// ---- image wrapper ----------------------------------------------------------

struct MpImage {
    ptr: ffi::ImagePtr,
}

impl MpImage {
    fn from_rgba(lib: &'static MpLib, width: u32, height: u32, rgba: &[u8]) -> Result<Self> {
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            bail!(
                "RGBA buffer is {} bytes but {width}x{height} needs {expected}",
                rgba.len()
            );
        }
        let mut ptr: ffi::ImagePtr = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: `rgba` outlives the call and MediaPipe copies the pixels.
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
            // SAFETY: `ptr` came from MpImageCreateFromUint8Data and is freed once.
            unsafe { (lib.image_free)(self.ptr) };
        }
    }
}

// ---- result parsing helpers -------------------------------------------------

unsafe fn copy_normalized_sets(
    sets: *mut NormalizedLandmarks,
    set_count: u32,
) -> Vec<Vec<LandmarkPoint>> {
    if sets.is_null() || set_count == 0 {
        return Vec::new();
    }
    // SAFETY: `sets` points at `set_count` live NormalizedLandmarks values.
    let sets = unsafe { std::slice::from_raw_parts(sets, set_count as usize) };
    sets.iter()
        .map(|set| {
            if set.landmarks.is_null() || set.landmarks_count == 0 {
                return Vec::new();
            }
            // SAFETY: `landmarks` holds `landmarks_count` live items.
            let items = unsafe { std::slice::from_raw_parts(set.landmarks, set.landmarks_count as usize) };
            items.iter().map(convert_normalized).collect()
        })
        .collect()
}

fn convert_normalized(l: &NormalizedLandmark) -> LandmarkPoint {
    LandmarkPoint {
        x: l.x,
        y: l.y,
        z: l.z,
        visibility: l.has_visibility.then_some(l.visibility),
        presence: l.has_presence.then_some(l.presence),
    }
}

unsafe fn copy_world_sets(sets: *mut Landmarks, set_count: u32) -> Vec<Vec<WorldPoint>> {
    if sets.is_null() || set_count == 0 {
        return Vec::new();
    }
    // SAFETY: `sets` points at `set_count` live Landmarks values.
    let sets = unsafe { std::slice::from_raw_parts(sets, set_count as usize) };
    sets.iter()
        .map(|set| {
            if set.landmarks.is_null() || set.landmarks_count == 0 {
                return Vec::new();
            }
            // SAFETY: `landmarks` holds `landmarks_count` live items.
            let items = unsafe { std::slice::from_raw_parts(set.landmarks, set.landmarks_count as usize) };
            items.iter().map(convert_world).collect()
        })
        .collect()
}

fn convert_world(l: &Landmark) -> WorldPoint {
    WorldPoint { x: l.x, y: l.y, z: l.z }
}

unsafe fn copy_category_sets(sets: *mut Categories, set_count: u32) -> Vec<Vec<Blendshape>> {
    if sets.is_null() || set_count == 0 {
        return Vec::new();
    }
    // SAFETY: `sets` points at `set_count` live Categories values.
    let sets = unsafe { std::slice::from_raw_parts(sets, set_count as usize) };
    sets.iter()
        .map(|set| {
            if set.categories.is_null() || set.categories_count == 0 {
                return Vec::new();
            }
            // SAFETY: `categories` holds `categories_count` live items.
            let items = unsafe { std::slice::from_raw_parts(set.categories, set.categories_count as usize) };
            items
                .iter()
                .map(|c| {
                    let name = if c.category_name.is_null() {
                        None
                    } else {
                        // SAFETY: category_name is a NUL-terminated string owned by the result.
                        Some(unsafe { CStr::from_ptr(c.category_name) }.to_string_lossy().into_owned())
                    };
                    Blendshape { index: c.index, name, score: c.score }
                })
                .collect()
        })
        .collect()
}

// ---- pose landmarker --------------------------------------------------------

pub struct PoseLandmarker {
    ptr: ffi::PoseLandmarkerPtr,
}

impl PoseLandmarker {
    fn new(model: &Path, num_poses: c_int, min_confidence: f32) -> Result<Self> {
        let lib = ffi::lib()?;
        let model = ffi::cstring_path(model)?;
        let options = ffi::PoseLandmarkerOptions {
            base_options: ffi::BaseOptions::for_model_path(model.as_ptr()),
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
        // SAFETY: options are valid for the call; model path CString outlives it.
        let status = unsafe { (lib.pose_create)(&options as *const _ as *mut _, &mut landmarker, &mut error) };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        Ok(Self { ptr: landmarker })
    }

    fn detect(&mut self, image: &MpImage, timestamp_ms: i64) -> Result<Vec<PoseDetection>> {
        let lib = ffi::lib()?;
        let mut result = ffi::PoseLandmarkerResult::empty();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: result/error are valid out-params; image lives through the call.
        let status = unsafe {
            (lib.pose_detect_video)(
                self.ptr,
                image.ptr,
                &ffi::NO_IMAGE_PROCESSING,
                timestamp_ms,
                &mut result,
                &mut error,
            )
        };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        let count = result.pose_landmarks_count as usize;
        let mut landmarks = unsafe { copy_normalized_sets(result.pose_landmarks, result.pose_landmarks_count) };
        let mut worlds = unsafe { copy_world_sets(result.pose_world_landmarks, result.pose_world_landmarks_count) };
        // SAFETY: result was populated by the call above and is closed once.
        unsafe { (lib.pose_close_result)(&mut result) };
        let mut detections = Vec::with_capacity(count);
        for i in 0..count {
            detections.push(PoseDetection {
                landmarks: if i < landmarks.len() { std::mem::take(&mut landmarks[i]) } else { Vec::new() },
                world_landmarks: if i < worlds.len() { std::mem::take(&mut worlds[i]) } else { Vec::new() },
            });
        }
        Ok(detections)
    }
}

impl Drop for PoseLandmarker {
    fn drop(&mut self) {
        if let Ok(lib) = ffi::lib() {
            let mut error: *mut c_char = ptr::null_mut();
            // SAFETY: ptr came from MpPoseLandmarkerCreate and is closed once.
            unsafe { (lib.pose_close)(self.ptr, &mut error) };
            if !error.is_null() {
                // SAFETY: error is the close call's out-param.
                unsafe { (lib.error_free)(error) };
            }
        }
    }
}

// ---- face landmarker --------------------------------------------------------

pub struct FaceLandmarker {
    ptr: ffi::FaceLandmarkerPtr,
}

impl FaceLandmarker {
    fn new(model: &Path, num_faces: c_int, min_confidence: f32) -> Result<Self> {
        let lib = ffi::lib()?;
        let model = ffi::cstring_path(model)?;
        let options = ffi::FaceLandmarkerOptions {
            base_options: ffi::BaseOptions::for_model_path(model.as_ptr()),
            running_mode: ffi::RUNNING_MODE_VIDEO,
            num_faces,
            min_face_detection_confidence: min_confidence,
            min_face_presence_confidence: min_confidence,
            min_tracking_confidence: min_confidence,
            output_face_blendshapes: true,
            output_facial_transformation_matrixes: false,
            result_callback: None,
        };
        let mut landmarker: ffi::FaceLandmarkerPtr = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: options are valid for the call; model path CString outlives it.
        let status = unsafe { (lib.face_create)(&options as *const _ as *mut _, &mut landmarker, &mut error) };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        Ok(Self { ptr: landmarker })
    }

    fn detect(&mut self, image: &MpImage, timestamp_ms: i64) -> Result<Vec<FaceDetection>> {
        let lib = ffi::lib()?;
        let mut result = ffi::FaceLandmarkerResult::empty();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: result/error are valid out-params; image lives through the call.
        let status = unsafe {
            (lib.face_detect_video)(
                self.ptr,
                image.ptr,
                &ffi::NO_IMAGE_PROCESSING,
                timestamp_ms,
                &mut result,
                &mut error,
            )
        };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        let count = result.face_landmarks_count as usize;
        let mut landmarks = unsafe { copy_normalized_sets(result.face_landmarks, result.face_landmarks_count) };
        let mut shapes = unsafe { copy_category_sets(result.face_blendshapes, result.face_blendshapes_count) };
        // SAFETY: result was populated by the call above and is closed once.
        unsafe { (lib.face_close_result)(&mut result) };
        let mut detections = Vec::with_capacity(count);
        for i in 0..count {
            detections.push(FaceDetection {
                landmarks: if i < landmarks.len() { std::mem::take(&mut landmarks[i]) } else { Vec::new() },
                blendshapes: if i < shapes.len() { std::mem::take(&mut shapes[i]) } else { Vec::new() },
            });
        }
        Ok(detections)
    }
}

impl Drop for FaceLandmarker {
    fn drop(&mut self) {
        if let Ok(lib) = ffi::lib() {
            let mut error: *mut c_char = ptr::null_mut();
            // SAFETY: ptr came from MpFaceLandmarkerCreate and is closed once.
            unsafe { (lib.face_close)(self.ptr, &mut error) };
            if !error.is_null() {
                // SAFETY: error is the close call's out-param.
                unsafe { (lib.error_free)(error) };
            }
        }
    }
}

// ---- hand landmarker --------------------------------------------------------

pub struct HandLandmarker {
    ptr: ffi::HandLandmarkerPtr,
}

impl HandLandmarker {
    fn new(model: &Path, num_hands: c_int, min_confidence: f32) -> Result<Self> {
        let lib = ffi::lib()?;
        let model = ffi::cstring_path(model)?;
        let options = ffi::HandLandmarkerOptions {
            base_options: ffi::BaseOptions::for_model_path(model.as_ptr()),
            running_mode: ffi::RUNNING_MODE_VIDEO,
            num_hands,
            min_hand_detection_confidence: min_confidence,
            min_hand_presence_confidence: min_confidence,
            min_tracking_confidence: min_confidence,
            result_callback: None,
        };
        let mut landmarker: ffi::HandLandmarkerPtr = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: options are valid for the call; model path CString outlives it.
        let status = unsafe { (lib.hand_create)(&options as *const _ as *mut _, &mut landmarker, &mut error) };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        Ok(Self { ptr: landmarker })
    }

    fn detect(&mut self, image: &MpImage, timestamp_ms: i64) -> Result<Vec<HandDetection>> {
        let lib = ffi::lib()?;
        let mut result = ffi::HandLandmarkerResult::empty();
        let mut error: *mut c_char = ptr::null_mut();
        // SAFETY: result/error are valid out-params; image lives through the call.
        let status = unsafe {
            (lib.hand_detect_video)(
                self.ptr,
                image.ptr,
                &ffi::NO_IMAGE_PROCESSING,
                timestamp_ms,
                &mut result,
                &mut error,
            )
        };
        if status != ffi::STATUS_OK {
            return Err(ffi::take_error(lib, status, error));
        }
        let count = result.hand_landmarks_count as usize;
        let mut landmarks = unsafe { copy_normalized_sets(result.hand_landmarks, result.hand_landmarks_count) };
        let mut worlds = unsafe { copy_world_sets(result.hand_world_landmarks, result.hand_world_landmarks_count) };
        let handedness = unsafe { copy_category_sets(result.handedness, result.handedness_count) };
        // SAFETY: result was populated by the call above and is closed once.
        unsafe { (lib.hand_close_result)(&mut result) };
        let mut detections = Vec::with_capacity(count);
        for i in 0..count {
            let (label, score) = handedness
                .get(i)
                .and_then(|set| set.iter().max_by(|a, b| a.score.total_cmp(&b.score)))
                .map(|c| (c.name.clone(), Some(c.score)))
                .unwrap_or((None, None));
            detections.push(HandDetection {
                handedness: label,
                handedness_score: score,
                landmarks: if i < landmarks.len() { std::mem::take(&mut landmarks[i]) } else { Vec::new() },
                world_landmarks: if i < worlds.len() { std::mem::take(&mut worlds[i]) } else { Vec::new() },
            });
        }
        Ok(detections)
    }
}

impl Drop for HandLandmarker {
    fn drop(&mut self) {
        if let Ok(lib) = ffi::lib() {
            let mut error: *mut c_char = ptr::null_mut();
            // SAFETY: ptr came from MpHandLandmarkerCreate and is closed once.
            unsafe { (lib.hand_close)(self.ptr, &mut error) };
            if !error.is_null() {
                // SAFETY: error is the close call's out-param.
                unsafe { (lib.error_free)(error) };
            }
        }
    }
}

// ---- multi-task detector ----------------------------------------------------

/// Runs pose, hand and face landmarkers on each RGBA frame.
pub struct Detector {
    pose: Option<PoseLandmarker>,
    hand: Option<HandLandmarker>,
    face: Option<FaceLandmarker>,
    last_timestamp_ms: i64,
    config: DetectorConfig,
}

impl Detector {
    /// Load the configured models. Landmarkers are created in VIDEO mode.
    pub fn new(config: DetectorConfig) -> Result<Self> {
        // Load the native library first so a missing DLL fails with a clear message.
        ffi::lib()?;
        let pose = if config.enable_pose {
            Some(
                PoseLandmarker::new(&config.pose_model, config.num_poses, config.min_confidence)
                    .with_context(|| format!("failed to create pose landmarker ({})", config.pose_model.display()))?,
            )
        } else {
            None
        };
        let hand = if config.enable_hands {
            Some(
                HandLandmarker::new(&config.hand_model, config.num_hands, config.min_confidence)
                    .with_context(|| format!("failed to create hand landmarker ({})", config.hand_model.display()))?,
            )
        } else {
            None
        };
        let face = if config.enable_faces {
            Some(
                FaceLandmarker::new(&config.face_model, config.num_faces, config.min_confidence)
                    .with_context(|| format!("failed to create face landmarker ({})", config.face_model.display()))?,
            )
        } else {
            None
        };
        Ok(Self { pose, hand, face, last_timestamp_ms: -1, config })
    }

    /// (pose, hands, faces) currently enabled.
    pub fn enabled(&self) -> (bool, bool, bool) {
        (self.pose.is_some(), self.hand.is_some(), self.face.is_some())
    }

    /// Enable or disable pose detection at runtime; enabling (re)creates the
    /// landmarker with the configured model.
    pub fn set_pose_enabled(&mut self, enabled: bool) -> Result<()> {
        match (enabled, self.pose.is_some()) {
            (true, false) => {
                let pose = PoseLandmarker::new(&self.config.pose_model, self.config.num_poses, self.config.min_confidence)
                    .with_context(|| format!("failed to create pose landmarker ({})", self.config.pose_model.display()))?;
                self.pose = Some(pose);
            }
            (false, true) => self.pose = None,
            _ => {}
        }
        Ok(())
    }

    /// Enable or disable hand detection at runtime.
    pub fn set_hands_enabled(&mut self, enabled: bool) -> Result<()> {
        match (enabled, self.hand.is_some()) {
            (true, false) => {
                let hand = HandLandmarker::new(&self.config.hand_model, self.config.num_hands, self.config.min_confidence)
                    .with_context(|| format!("failed to create hand landmarker ({})", self.config.hand_model.display()))?;
                self.hand = Some(hand);
            }
            (false, true) => self.hand = None,
            _ => {}
        }
        Ok(())
    }

    /// Enable or disable face detection at runtime.
    pub fn set_faces_enabled(&mut self, enabled: bool) -> Result<()> {
        match (enabled, self.face.is_some()) {
            (true, false) => {
                let face = FaceLandmarker::new(&self.config.face_model, self.config.num_faces, self.config.min_confidence)
                    .with_context(|| format!("failed to create face landmarker ({})", self.config.face_model.display()))?;
                self.face = Some(face);
            }
            (false, true) => self.face = None,
            _ => {}
        }
        Ok(())
    }

    /// Detect on one RGBA8 frame. `timestamp_ms` is forced strictly increasing
    /// (MediaPipe VIDEO mode rejects non-increasing timestamps); the timestamp
    /// actually used is returned in [`FrameResult::timestamp_ms`].
    pub fn detect(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        timestamp_ms: i64,
    ) -> Result<FrameResult> {
        let lib = ffi::lib()?;
        let timestamp_ms = if timestamp_ms <= self.last_timestamp_ms {
            self.last_timestamp_ms.saturating_add(1)
        } else {
            timestamp_ms
        };
        self.last_timestamp_ms = timestamp_ms;

        let image = MpImage::from_rgba(lib, width, height, rgba)?;
        let poses = match self.pose.as_mut() {
            Some(pose) => pose.detect(&image, timestamp_ms)?,
            None => Vec::new(),
        };
        let hands = match self.hand.as_mut() {
            Some(hand) => hand.detect(&image, timestamp_ms)?,
            None => Vec::new(),
        };
        let faces = match self.face.as_mut() {
            Some(face) => face.detect(&image, timestamp_ms)?,
            None => Vec::new(),
        };
        Ok(FrameResult { timestamp_ms, width, height, poses, hands, faces })
    }
}
