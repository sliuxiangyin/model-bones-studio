//! 面部自动标注（运行时）。
//!
//! 用 MediaPipe Face Landmarker 在本工程离屏渲染出的面部图上取 landmark，
//! 再经深度缓冲回投影进 SHA 空间，产出可直接喂给骨架生成与权重规则的锚点。
//!
//! **左右约定是实测出来的，不是假设**：MediaPipe 的 canonical mesh 与输入
//! 图像左右相反 —— 索引 468-472（官方文档中的"左虹膜"）落在被摄者的**右**眼
//! （SHA -X）。本模块按实测结果把两组对调，并在每处标注，避免以后有人
//! "修正"回去。资产本身左右对称，所以这个错误在数值上看不出来，只能靠
//! landmark 的已知不对称语义发现。

use std::num::NonZeroU32;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use glam::{Vec3, Vec4};
use mediapipe::{Confidence, FaceLandmarker, Image, ModelSource, NormalizedLandmark, Size};

use crate::face_shot::{FaceFrame, FaceShotOptions, make_renderer, render_face_frame_with};
use crate::loader::LoadedCharacter;
use crate::render::backend::GpuRenderer;

/// MediaPipe canonical indices that land on the subject's RIGHT eye (SHA -X).
const MP_IRIS_RIGHT_EYE: [usize; 5] = [468, 469, 470, 471, 472];
const MP_RING_RIGHT_EYE: [usize; 16] = [
    33, 7, 163, 144, 145, 153, 154, 155, 133, 173, 157, 158, 159, 160, 161, 246,
];
const MP_BROW_RIGHT_EYE: [usize; 10] = [70, 63, 105, 66, 107, 55, 65, 52, 53, 46];

/// MediaPipe canonical indices that land on the subject's LEFT eye (SHA +X).
const MP_IRIS_LEFT_EYE: [usize; 5] = [473, 474, 475, 476, 477];
const MP_RING_LEFT_EYE: [usize; 16] = [
    263, 249, 390, 373, 374, 380, 381, 382, 362, 398, 384, 385, 386, 387, 388, 466,
];
const MP_BROW_LEFT_EYE: [usize; 10] = [300, 293, 334, 296, 336, 284, 282, 283, 276, 275];

/// Outer lip contour.
const MP_LIPS: [usize; 20] = [
    61, 146, 91, 181, 84, 17, 314, 405, 321, 375, 291, 409, 270, 269, 267, 0, 37, 39, 40, 185,
];
const MP_NOSE_TIP: usize = 4;
const MP_CHIN: usize = 152;

/// Anchors for one side of the face, in SHA character space.
#[derive(Debug, Default, Clone)]
pub struct FaceSide {
    /// Eyeball pivot: the bounding-box centre of the eyeball mesh. This is
    /// the geometric truth; the model's iris is only a cross-check.
    pub eye_pivot: Option<Vec3>,
    /// Eyelid rim points in MediaPipe's semantic order (outer corner first).
    pub eye_ring: Vec<Vec3>,
    /// Brow points.
    pub brow: Vec<Vec3>,
    /// Iris centre reported by the model (cross-check only).
    pub iris_model: Option<Vec3>,
}

/// Everything the face pipeline needs from one annotated character.
#[derive(Debug, Default, Clone)]
pub struct FaceAnchors {
    /// SHA +X.
    pub left: FaceSide,
    /// SHA -X.
    pub right: FaceSide,
    pub lips: Vec<Vec3>,
    pub nose: Option<Vec3>,
    pub chin: Option<Vec3>,
    /// Number of landmarks the model produced.
    pub landmark_count: usize,
    /// Every landmark indexed by its MediaPipe index (`None` = the pixel had
    /// no geometry depth). This is the raw input for the FaceIt landmark
    /// mapping in `model_core::face::faceit`.
    pub all: Vec<Option<Vec3>>,
}

/// Turn a normalized landmark pixel into a SHA-space point using the depth
/// buffer the renderer wrote. Returns None when no pixel around the landmark
/// carries geometry (background) or it falls outside the frame.
///
/// Depth is the **front-most** valid sample in the searched window, and the
/// resulting 3D point is cast through **that pixel**, not the centre one.
/// Landmarks on a silhouette edge (outer canthus, jaw line under the cheek)
/// land on a pixel where the skin has no triangle; reusing the neighbour's
/// depth along the centre ray would push the point metres behind the head
/// (SHA y ≈ +0.1…+0.45, i.e. inside the skull). Snapping to the pixel that
/// actually carries the surface keeps the point on the silhouette, which is
/// what FaceIt's ShrinkWrap projection does too.
///
/// The search grows 1 → 2 → 4 → 8 px and stops at the first radius that hits
/// geometry. Without hair the jaw contour of MediaPipe's face model lands just
/// outside the character's chin (all of 58/132/148/149/152/175/176/377/378/400
/// read background at 1 px), so a fixed 3×3 is too small there.
fn backproject(frame: &FaceFrame, landmark: &NormalizedLandmark) -> Option<Vec3> {
    let point = landmark.point;
    let column = (point.x() * frame.width as f32).floor() as i64;
    let row = (point.y() * frame.height as f32).floor() as i64;
    if column < 0 || row < 0 || column >= frame.width as i64 || row >= frame.height as i64 {
        return None;
    }
    // (column, row, depth) of the front-most sample found so far.
    let mut best: Option<(i64, i64, f32)> = None;
    'search: for radius in [1_i64, 2, 4, 8] {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let (x, y) = (column + dx, row + dy);
                if x < 0 || y < 0 || x >= frame.width as i64 || y >= frame.height as i64 {
                    continue;
                }
                let sample = frame.depth[y as usize * frame.width as usize + x as usize];
                if !sample.is_finite() || sample >= 0.99999 {
                    continue;
                }
                if best.is_none_or(|(_, _, front)| sample < front) {
                    best = Some((x, y, sample));
                }
            }
        }
        if best.is_some() {
            break 'search;
        }
    }
    let (column, row, depth) = best?;
    let ndc = Vec4::new(
        (column as f32 + 0.5) / frame.width as f32 * 2.0 - 1.0,
        1.0 - (row as f32 + 0.5) / frame.height as f32 * 2.0,
        depth,
        1.0,
    );
    let world = frame.view_projection_inverse * ndc;
    let world = world.truncate() / world.w;
    // GLB scene (X right, Y up, Z forward) -> SHA (X right, Y back, Z up).
    Some(Vec3::new(world.x, -world.z, world.y))
}

fn group(frame: &FaceFrame, landmarks: &[NormalizedLandmark], indices: &[usize]) -> Vec<Vec3> {
    indices
        .iter()
        .filter_map(|index| landmarks.get(*index).and_then(|lm| backproject(frame, lm)))
        .collect()
}

fn centroid(
    frame: &FaceFrame,
    landmarks: &[NormalizedLandmark],
    indices: &[usize],
) -> Option<Vec3> {
    let points = group(frame, landmarks, indices);
    if points.is_empty() {
        return None;
    }
    Some(points.iter().fold(Vec3::ZERO, |sum, point| sum + *point) / points.len() as f32)
}

/// GLB scene-space bounds -> SHA-space centre.
fn sha_center(min: Vec3, max: Vec3) -> Vec3 {
    let center = (min + max) * 0.5;
    Vec3::new(center.x, -center.z, center.y)
}

/// Eyeball pivots from the drawn part bounds.
///
/// The eyeball meshes are the near-cubic bounding boxes among the "眼" parts:
/// a sphere is the only facial part that is that compact. The name is only a
/// prior; the shape test is the judgement.
///
/// Exported models often ship both eyes as one mesh ("HG_Eyes"), whose box is
/// a flat slab rather than a cube -- the shape test rejects it and the caller
/// falls back to the landmark ring. That is the right outcome: a slab box
/// centred between the eyes is not an eyeball pivot.
fn eyeball_pivots(frame: &FaceFrame) -> (Option<Vec3>, Option<Vec3>) {
    let mut left = None;
    let mut right = None;
    for (node, _, _, min, max) in &frame.part_bounds {
        let is_eye = crate::face_shot::node_matches(node, "眼")
            || crate::face_shot::node_matches(node, "eye");
        if !is_eye {
            continue;
        }
        let extent = *max - *min;
        let longest = extent.x.max(extent.y).max(extent.z);
        let shortest = extent.x.min(extent.y).min(extent.z);
        if shortest <= 0.0 || longest / shortest > 1.6 {
            continue;
        }
        let center = sha_center(*min, *max);
        if center.x > 0.0 {
            left = Some(center);
        } else {
            right = Some(center);
        }
    }
    (left, right)
}

/// SHA (Z-up) -> GLB scene space (Y-up).
///
/// `glb_point_to_sha` is `(x, -z, y)`, so the inverse is `(x, z, -y)`.
fn sha_to_glb(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.z, -point.y)
}

/// Fit the active head labels in rest space, including on a merged body mesh.
fn region_points<'a>(
    loaded: &'a LoadedCharacter,
    region: crate::loader::BodyRegion,
) -> impl Iterator<Item = Vec3> + 'a {
    let bit = region.bit();
    loaded
        .body_mesh
        .positions
        .iter()
        .zip(&loaded.display_regions.labels)
        .filter_map(move |(&point, label)| (label.bit() == bit).then_some(point))
}

fn head_framing(loaded: &LoadedCharacter) -> Option<(Vec3, f32)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for p in region_points(loaded, crate::loader::BodyRegion::Head) {
        if p.is_finite() {
            let p = sha_to_glb(p);
            min = min.min(p);
            max = max.max(p);
        }
    }
    let span = max - min;
    if !span.is_finite() || span.x <= 0.0 || span.y <= 0.0 {
        return None;
    }
    // Fit both axes in the square image, leaving room for perspective and the jaw.
    let half = span.x.max(span.y).max(span.z) * 0.78;
    Some((
        (min + max) * 0.5,
        crate::face_shot::radius_for_half_height(half),
    ))
}

fn landmark_framing(
    loaded: &LoadedCharacter,
    sources: &std::collections::HashMap<String, String>,
) -> Option<(Vec3, f32)> {
    // 1. Body annotation landmarks -- but only the measured ones. A head
    //    landmark that came from the T-pose proportions is exactly what this
    //    pipeline is meant to replace; framing the shot by it points the
    //    camera at the wrong place and the face is never found.
    let measured = |id: &str| {
        sources
            .get(id)
            .map(|source| source != "geometry_t_pose")
            .unwrap_or(false)
    };
    let point = |id| {
        measured(id)
            .then(|| loaded.landmarks.iter().find(|p| p.id == id).map(|p| p.position))
            .flatten()
            .map(sha_to_glb)
    };
    let head = point("head");
    let neck = point("neck");
    if let (Some(head), Some(neck)) = (head, neck) {
        let span = (head - neck).length();
        // Head to neck is a hand's width on a human; anything outside this
        // range means the annotation cannot be used for framing.
        if (0.02..0.5).contains(&span) {
            // The head landmark sits on the face's mid-line, a little below
            // the eye line, so the centre is lifted a quarter of the span.
            let center = head + Vec3::Y * (span * 0.25);
            return Some((center, crate::face_shot::radius_for_half_height(span * 1.4)));
        }
    }

    None
}

fn geometry_framing(loaded: &LoadedCharacter, with_hair: bool) -> Option<(Vec3, f32)> {
    // Face parts' bounds plus the top of the body mesh.
    let selected = crate::face_shot::select_face_parts(&loaded.parts, with_hair);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for part in &loaded.parts {
        let chosen = selected
            .iter()
            .any(|(node, primitive)| node == &part.node && *primitive == part.primitive);
        if !chosen || part.is_body {
            continue;
        }
        min = min.min(part.min);
        max = max.max(part.max);
    }
    if min.is_finite() && max.is_finite() {
        let face_center = (min + max) * 0.5;
        let skull_top = loaded
            .parts
            .iter()
            .filter(|part| part.is_body)
            .map(|part| part.max.y)
            .fold(f32::NEG_INFINITY, f32::max);
        if skull_top.is_finite() {
            // The face mesh carries no forehead or chin, so the span up to
            // the crown decides how much room the frame needs.
            let span = (skull_top - face_center.y).max(0.02);
            return Some((
                face_center,
                crate::face_shot::radius_for_half_height(span * 1.35),
            ));
        }
    }

    // 3. Last resort: the model has no separate face parts at all. Frame the
    //    top of the body mesh -- a head and neck take about an eighth of a
    //    standing body. This only decides where the camera looks; no
    //    skeleton coordinate is taken from it.
    let body_bounds = loaded.parts.iter().filter(|part| part.is_body).fold(
        None,
        |acc: Option<(Vec3, Vec3)>, part| {
            Some(match acc {
                None => (part.min, part.max),
                Some((min, max)) => (min.min(part.min), max.max(part.max)),
            })
        },
    );
    let Some((min, max)) = body_bounds else {
        return None;
    };
    let height = (max.y - min.y).max(1e-3);
    let half_height = height * 0.065;
    let center = Vec3::new(
        (min.x + max.x) * 0.5,
        max.y - half_height,
        (min.z + max.z) * 0.5,
    );
    Some((
        center,
        crate::face_shot::radius_for_half_height(half_height),
    ))
}

/// Annotate one character: render the face, run the landmark model, and
/// project the result back into the character's own space.
pub fn annotate_face(character: &Path, model: &Path) -> Result<FaceAnchors> {
    annotate_face_with_hair(character, model, true)
}

/// Same as [`annotate_face`], but the caller decides whether hair is drawn.
///
/// Hair is fine for detection (MediaPipe only needs a face) but wrong for
/// depth: the fringe sits in front of the forehead skin, so the forehead
/// landmarks (MediaPipe 9/10/151) back-project onto hair instead of skin.
/// Callers that need skin depth (the FaceIt landmark map) pass `false`.
pub fn annotate_face_with_hair(
    character: &Path,
    model: &Path,
    with_hair: bool,
) -> Result<FaceAnchors> {
    // 读取最新身体/面部标注后再取景，与独立 `--auto-detect-face` 的命令行路径一致。
    let loaded = crate::loader::load_glb(character)?;
    let mut renderer = make_renderer(character, 1024, 1024)?;
    annotate_face_with_renderer(character, model, with_hair, &mut renderer, &loaded)
}

use std::sync::{Mutex, OnceLock, mpsc};

type FaceReply = Result<Option<FaceAnchors>>;
type FaceSession = (mpsc::Sender<FaceFrame>, mpsc::Receiver<FaceReply>);
type FaceJob = Box<dyn FnOnce() + Send>;

// Keep construction, all framing retries and destruction on one worker per session.
// The native destructor can block for tens of seconds after inference.
fn face_session(character: &Path, model: &Path) -> Result<FaceSession> {
    use model_core::arp::binding_store::timing;
    use std::time::Instant;
    static WORKERS: OnceLock<mpsc::SyncSender<FaceJob>> = OnceLock::new();
    let workers = WORKERS.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<FaceJob>(0);
        let jobs = std::sync::Arc::new(Mutex::new(rx));
        for _ in 0..2 {
            let jobs = jobs.clone();
            std::thread::spawn(move || loop {
                let job = jobs.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok(job) = job else { break };
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
            });
        }
        tx
    });
    let (frames, rx) = mpsc::channel::<FaceFrame>();
    let (tx, results) = mpsc::channel();
    let path = character.to_owned();
    let model = model.to_owned();
    let queued = Instant::now();
    workers.send(Box::new(move || {
        timing(&path, "面部检测 / 排队", queued.elapsed());
        let Some(first) = rx.recv().ok() else { return };
        let start = Instant::now();
        let create = || -> Result<_> {
            FaceLandmarker::builder(ModelSource::path(&model))
                .num_faces(NonZeroU32::MIN)
                .min_face_detection_confidence(Confidence::new(0.5)?)
                .build().context("failed to create the MediaPipe face landmarker")
        };
        let mut detector = match create() {
            Ok(detector) => detector,
            Err(e) => { let _ = tx.send(Err(e)); return; }
        };
        timing(&path, "面部检测 / 初始化", start.elapsed());
        for frame in std::iter::once(first).chain(rx) {
            let start = Instant::now();
            let reply = (|| -> FaceReply {
                let size = Size { width: frame.width, height: frame.height };
                let image = Image::from_rgba(size, &frame.color)
                    .context("failed to hand the rendered frame to MediaPipe")?;
                let result = detector.detect(&image).context("MediaPipe face landmark inference failed")?;
                result.landmarks.first().map(|points| anchors_from_frame(&frame, points)).transpose()
            })();
            timing(&path, "面部检测 / 推理与回投", start.elapsed());
            let retry = matches!(reply, Ok(None));
            if tx.send(reply).is_err() || !retry { break; }
        }
        let start = Instant::now();
        drop(detector);
        timing(&path, "面部检测 / 后台释放", start.elapsed());
    })).map_err(|_| anyhow::anyhow!("无法启动面部检测"))?;
    Ok((frames, results))
}

/// 与 `annotate_face_with_hair` 相同，但复用调用方的离屏渲染器与已加载角色快照。
///
/// `--arp-e2e` 全链路只创建一个 wgpu instance；`loaded` 必须是已写入身体标注后的
/// 最新快照（取景读 `head/neck` 地标与头部分区）。
pub(crate) fn annotate_face_with_renderer(
    character: &Path,
    model: &Path,
    with_hair: bool,
    renderer: &mut GpuRenderer,
    loaded: &LoadedCharacter,
) -> Result<FaceAnchors> {
    let mut options = FaceShotOptions {
        width: 1024,
        height: 1024,
        with_hair,
        verbose: false,
        // 1.15 只按包围盒算，透视会把突前的下巴放大，实测下巴被切出画面，
        // MediaPipe 的下颌点（148/152/175/176/377/400）全落在画面外或背景上。
        margin: 1.45,
        ..FaceShotOptions::default()
    };
    let head = head_framing(loaded);
    let geometry = geometry_framing(loaded, with_hair);
    let landmarks = landmark_framing(loaded, &crate::loader::body_landmark_sources(character));
    let (frames, results) = face_session(character, model)?;
    let mut shots: Vec<_> = [head, geometry, landmarks]
        .into_iter()
        .flatten()
        .map(Some)
        .collect();
    shots.dedup();
    if shots.is_empty() {
        shots.push(None);
    }
    for shot in shots {
        options.frame_center = shot.map(|(center, _)| center);
        options.frame_radius = shot.map(|(_, radius)| radius);
        let frame = render_face_frame_with(renderer, character, &options, None)?;
        frames.send(frame).map_err(|_| anyhow::anyhow!("面部检测线程已退出"))?;
        if let Some(anchors) = results.recv().context("面部检测未返回结果")?? {
            return Ok(anchors);
        }
    }
    bail!("MediaPipe 未识别到人脸，请检查头部分区、模型朝向及五官是否被遮挡")
}

fn anchors_from_frame(frame: &FaceFrame, landmarks: &[NormalizedLandmark]) -> Result<FaceAnchors> {
    let (pivot_left, pivot_right) = eyeball_pivots(&frame);
    let ring_left = group(&frame, landmarks, &MP_RING_LEFT_EYE);
    let ring_right = group(&frame, landmarks, &MP_RING_RIGHT_EYE);
    let iris_left = centroid(&frame, landmarks, &MP_IRIS_LEFT_EYE);
    let iris_right = centroid(&frame, landmarks, &MP_IRIS_RIGHT_EYE);
    // Eyeball pivot, best source first: the drawn eyeball mesh (geometry),
    // then the eyelid ring's centre (a mesh that carries both eyes in one
    // part has no usable box), then the iris point.
    let pivot_of = |geometry: Option<Vec3>, ring: &[Vec3], iris: Option<Vec3>| {
        geometry
            .or_else(|| {
                (!ring.is_empty())
                    .then(|| ring.iter().fold(Vec3::ZERO, |sum, p| sum + *p) / ring.len() as f32)
            })
            .or(iris)
    };
    Ok(FaceAnchors {
        left: FaceSide {
            eye_pivot: pivot_of(pivot_left, &ring_left, iris_left),
            eye_ring: ring_left,
            brow: group(&frame, landmarks, &MP_BROW_LEFT_EYE),
            iris_model: iris_left,
        },
        right: FaceSide {
            eye_pivot: pivot_of(pivot_right, &ring_right, iris_right),
            eye_ring: ring_right,
            brow: group(&frame, landmarks, &MP_BROW_RIGHT_EYE),
            iris_model: iris_right,
        },
        lips: group(&frame, landmarks, &MP_LIPS),
        nose: landmarks
            .get(MP_NOSE_TIP)
            .and_then(|lm| backproject(&frame, lm)),
        chin: landmarks
            .get(MP_CHIN)
            .and_then(|lm| backproject(&frame, lm)),
        landmark_count: landmarks.len(),
        all: landmarks.iter().map(|lm| backproject(&frame, lm)).collect(),
    })
}

/// Human-readable summary of one annotation result.
pub fn format_report(anchors: &FaceAnchors) -> String {
    let mut out = String::new();
    out.push_str(&format!("landmarks: {}\n", anchors.landmark_count));
    for (label, side) in [
        ("LEFT  (SHA +X)", &anchors.left),
        ("RIGHT (SHA -X)", &anchors.right),
    ] {
        out.push_str(&format!("{label}\n"));
        match side.eye_pivot {
            Some(pivot) => out.push_str(&format!(
                "    eye pivot (geometry) = ({:+.4},{:+.4},{:+.4})\n",
                pivot.x, pivot.y, pivot.z
            )),
            None => out.push_str("    eye pivot (geometry) = NOT FOUND\n"),
        }
        if let Some(iris) = side.iris_model {
            out.push_str(&format!(
                "    iris (model)         = ({:+.4},{:+.4},{:+.4})\n",
                iris.x, iris.y, iris.z
            ));
        }
        if let (Some(pivot), Some(iris)) = (side.eye_pivot, side.iris_model) {
            out.push_str(&format!(
                "    pivot vs iris offset = {:.4}\n",
                (iris - pivot).length()
            ));
        }
        out.push_str(&format!(
            "    eye ring points = {}   brow points = {}\n",
            side.eye_ring.len(),
            side.brow.len()
        ));
    }
    out.push_str(&format!("lip points = {}\n", anchors.lips.len()));
    // 唇部高度分布：面部权重规则要靠它划上下唇，实测值写进报告便于复核。
    if !anchors.lips.is_empty() {
        let mut z_values: Vec<f32> = anchors.lips.iter().map(|point| point.z).collect();
        z_values.sort_by(f32::total_cmp);
        let mid = z_values.len() / 2;
        let lower_half = &z_values[..mid];
        let upper_half = &z_values[mid..];
        let mean =
            |values: &[f32]| -> f32 { values.iter().sum::<f32>() / values.len().max(1) as f32 };
        out.push_str(&format!(
            "  lip z: min={:+.4} lower_mean={:+.4} upper_mean={:+.4} max={:+.4}\n",
            z_values.first().copied().unwrap_or(0.0),
            mean(lower_half),
            mean(upper_half),
            z_values.last().copied().unwrap_or(0.0)
        ));
    }
    match anchors.chin {
        Some(chin) => out.push_str(&format!(
            "chin = ({:+.4},{:+.4},{:+.4})\n",
            chin.x, chin.y, chin.z
        )),
        None => out.push_str("chin = no depth\n"),
    }
    match anchors.nose {
        Some(nose) => out.push_str(&format!(
            "nose tip = ({:+.4},{:+.4},{:+.4})\n",
            nose.x, nose.y, nose.z
        )),
        None => out.push_str("nose tip = no depth\n"),
    }
    out
}
