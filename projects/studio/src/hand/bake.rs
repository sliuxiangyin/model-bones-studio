//! P2-7 手部关节烘焙：离屏渲染两只手的手背图 → MediaPipe 21 点 → 深度回投影
//! → 写 `<模型名>_hand_joints.json`。
//!
//! 这个命令是 `load_glb` 的唯一上游：它把需要 GPU 的那一步（渲染 + 检测）从
//! 加载路径里摘出来，跑一次、落盘、之后 GUI 与 headless 检查都读同一份坐标。
//!
//! 取景：只画身体节点（指头/五官/头发都不进图），用实测的手部包围盒显式取景
//! `--center/--radius` 那套逻辑，而不是自动包围盒——整只手只占身体框的一小块。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use glam::Vec3;

use crate::config::BoneName;
use crate::face_shot::{FaceShotOptions, make_renderer, render_face_frame_with};
use crate::hand::geometry;
use crate::hand_bones::{self, HandJointSet, HandPoints};
use crate::hand_landmarker;
use crate::loader::{LoadedCharacter, load_glb};
use crate::pose_detect::backproject::backproject_sha;
use crate::pose_detect::detect::PoseLandmarker;
use crate::pose_detect::mapping;
use crate::pose_detect::shot::{BodyShotOptions, render_body_frame_with};
use crate::render::backend::GpuRenderer;
use crate::runtime;
use crate::skeleton::DraftSkeleton;

/// 手背视角的候选 (yaw, pitch)：先试实测检出的手背侧，再试其它朝向。
/// 本资产在 +90 一侧检出 18/18、真正的掌面严格阈值 0/8，所以烘焙取手背；
/// 两侧都试是为了在手掌朝向不同的资产上不至于 0 检出。所有候选都评估完再按
/// landmark 置信度择优，不在第一个命中处 `break`。
const VIEW_CANDIDATES: [(f32, f32); 4] = [(0.0, 0.0), (0.0, -30.0), (0.0, 30.0), (180.0, 0.0)];

/// 离屏出图的边长：全身取景与手部取景共用。
pub(super) const SHOT_SIZE: u32 = 1024;

/// 手掌区域的取球半径：只留手掌，前臂与手指都不在里头。
pub(super) const PALM_REGION_RADIUS: f32 = 0.075;

/// world landmark 交叉校验的骨段长度相对偏差告警阈值。
/// 实测手背回投影相对 world 骨轴的中位偏差约 28–34%，所以阈值放到 50%，
/// 只抓整只手错位/点位顺序错这类 gross error，不对正常资产刷屏。
const WORLD_CHECK_WARN: f32 = 0.50;

/// 一次可用检测的评分与溯源信息。
struct BakeCandidate {
    points: HandPoints,
    handedness: String,
    handedness_score: Option<f32>,
    /// landmark 可见/存在置信度与左右分类置信度的加权和。
    quality: f32,
    yaw: f32,
    pitch: f32,
    /// 回投影骨段与 MediaPipe world 骨段的最大相对长度偏差。
    world_deviation: Option<f32>,
    /// 指链在网格手指上的贴合度（0..1）。
    coverage: f32,
    /// 指链到网格的平均距离（米）。
    fit: f32,
}

/// landmark 的 `visibility` / `presence` 与 handedness 分数合成单视角置信度。
/// 没有 visibility/presence 字段的 DLL 配置退回只用 handedness 分数。
fn detection_quality(detection: &hand_landmarker::HandDetection) -> f32 {
    let values: Vec<f32> = detection
        .landmarks
        .iter()
        .flat_map(|landmark| landmark.presence.or(landmark.visibility))
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0))
        .collect();
    let landmark_confidence = if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f32>() / values.len() as f32
    };
    let handedness = detection
        .handedness_score
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    (0.75 * landmark_confidence + 0.25 * handedness).clamp(0.0, 1.0)
}

/// 用 world landmarks 校验回投影：比较各骨段相对掌长的比例，整体缩放无关。
/// 取中位偏差，避免单个指尖点落错表面就刷屏。只做诊断/告警，不改点位——
/// 深度回投影取的是背侧皮肤，和 world 的骨轴长度本来就有毫米级系统偏差，
/// 拿它直接改坐标反而会引入新误差。
fn world_deviation(points: &HandPoints, world: &[Vec3]) -> Option<f32> {
    const SEGMENTS: [(usize, usize); 20] = [
        (0, 5), (5, 9), (9, 13), (13, 17),
        (0, 1), (1, 2), (2, 3), (3, 4),
        (5, 6), (6, 7), (7, 8),
        (9, 10), (10, 11), (11, 12),
        (13, 14), (14, 15), (15, 16),
        (17, 18), (18, 19), (19, 20),
    ];
    if world.len() < hand_bones::POINT_COUNT {
        return None;
    }
    let world_palm = (world[9] - world[0]).length();
    let image_palm = (points.middle_mcp() - points.wrist()).length();
    if world_palm < 1e-6 || image_palm < 1e-6 {
        return None;
    }
    let mut deviations: Vec<f32> = Vec::with_capacity(SEGMENTS.len());
    for (head, tail) in SEGMENTS {
        let world_ratio = (world[tail] - world[head]).length() / world_palm;
        let image_ratio = (points.point(tail) - points.point(head)).length() / image_palm;
        let deviation = (world_ratio - image_ratio).abs() / world_ratio.max(1e-6);
        if deviation.is_finite() {
            deviations.push(deviation);
        }
    }
    if deviations.is_empty() {
        return None;
    }
    deviations.sort_by(f32::total_cmp);
    Some(deviations[deviations.len() / 2])
}

/// 一只手在 SHA 空间的包围盒。
struct HandBox {
    min: Vec3,
    max: Vec3,
    /// 手腕骨头的位置：手掌区域与手部顶点都从它算起。
    wrist: Vec3,
    /// 手掌区域的三条主轴（按展幅从大到小）：掌长、掌宽、掌厚。
    palm_axes: Option<[Vec3; 3]>,
}

impl HandBox {
    fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    fn radius(&self) -> f32 {
        let extent = self.max - self.min;
        (0.5 * extent.max_element() * 1.25).max(0.25)
    }
}

/// 在身体网格里切出一只手：`|x|` 超过腕点、且在腕点附近一个 0.6 半径的球内。
///
/// 顺带算出掌面法线：这块区域本身就是「手」，点云的主轴就是手掌的三条轴。
fn hand_box(positions: &[Vec3], skeleton: &DraftSkeleton, left: bool) -> Option<HandBox> {
    let wrist_name = if left { BoneName::HandL.as_str() } else { BoneName::HandR.as_str() };
    let wrist = skeleton.bone(wrist_name)?.head;
    let region = geometry::hand_region(positions, wrist, left);
    if region.len() < 64 {
        return None;
    }
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for point in &region {
        min = min.min(*point);
        max = max.max(*point);
    }
    // 手掌区域（手腕附近的球）给出三条主轴：掌长最长，掌宽与掌厚次之。
    let palm = geometry::palm_region(positions, wrist, PALM_REGION_RADIUS);
    let palm_axes =
        geometry::principal_axes(&palm).map(|axes| [axes[0].0, axes[1].0, axes[2].0]);
    Some(HandBox { min, max, wrist, palm_axes })
}

/// 这只手的取景视角：正对掌面的两个机位优先，再退回固定候选。
///
/// 手指正对镜头（俯视或仰视）时在画面里被压成一小段，远节骨段回投影出来
/// 互相重叠；正对掌面时五指摊开，21 个点才分得开。掌长那条轴是手指的方向，
/// 拿它取景等于顺着手指看过去，看不出指节，只能从剩下两条轴里选。
fn view_candidates(palm_axes: Option<[Vec3; 3]>) -> Vec<(f32, f32)> {
    let mut views: Vec<(f32, f32)> = Vec::new();
    if let Some(axes) = palm_axes {
        for axis in [axes[1], axes[2]] {
            for sign in [1.0_f32, -1.0_f32] {
                let (yaw, pitch) = geometry::camera_angles(sha_to_glb(axis * sign));
                views.push((yaw, pitch));
            }
        }
    }
    views.extend(VIEW_CANDIDATES.iter().copied());
    views
}

/// SHA → GLB 场景空间（渲染器用的是 GLB 的 Y-up 坐标系）。
pub(super) fn sha_to_glb(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.z, -point.y)
}

/// GLB 场景空间 → SHA 空间。
pub(super) fn glb_to_sha(point: Vec3) -> Vec3 {
    Vec3::new(point.x, -point.z, point.y)
}

/// 取景半径：按手部顶点到取景中心的距离定，框要装得下整只手。
///
/// 视口的可见半高是 `radius * 3.2 * tan(22.5°) ≈ radius * 1.325`，所以把
/// 手部顶点到中心的距离（95 分位，避开个别离群点）换算成半径即可。
pub(super) fn framing_radius(region: &[Vec3], center: Vec3) -> f32 {
    if region.is_empty() {
        return 0.25;
    }
    let mut distances: Vec<f32> =
        region.iter().map(|point| point.distance(center)).collect();
    distances.sort_by(f32::total_cmp);
    // 用最远的手部顶点（指尖）定框，再夹到合理范围，避免个别离群点把框撑爆。
    let reach = distances[distances.len() - 1].clamp(0.12, 0.26);
    (reach / 1.3253 * 1.08).clamp(0.10, 0.30)
}

/// MediaPipe 人体检测定位出来的一只手。
pub(crate) struct HandPlacement {
    /// 取景中心（GLB 场景空间，渲染器用的坐标系）。
    pub(super) center: Vec3,
    /// 有序 Pose 锚点（SHA），仅用于确认手背方向。
    pub(super) wrist: Vec3,
    pub(super) index: Vec3,
    pub(super) pinky: Vec3,
    pub(super) reliable: bool,
}

/// 用 MediaPipe 人体检测定位两只手：掌心中心与手宽。
///
/// Pose 的 33 点里每只手带 wrist / index / pinky / thumb：index 与 pinky
/// 是掌指关节，两者中点就是掌心，两者之差就是手宽。取景框按真实手的大小
/// 给，不再靠「手腕以外的几何包围盒」去猜。检测不可用时返回空表，调用方
/// 回退到几何包围盒。
pub(super) fn detect_hand_placement(
    loaded: &LoadedCharacter,
    renderer: &mut GpuRenderer,
) -> HashMap<bool, HandPlacement> {
    let out = HashMap::new();
    let options = BodyShotOptions {
        width: SHOT_SIZE,
        height: SHOT_SIZE,
        ..BodyShotOptions::default()
    };
    let Ok(frame) = render_body_frame_with(renderer, loaded, &options) else {
        println!("  pose placement: 全身渲染失败，回退几何包围盒");
        return out;
    };
    let Ok(model) = runtime::resource("runtime/models/pose_landmarker_lite.task") else {
        return out;
    };
    let Ok(mut landmarker) = PoseLandmarker::new(&model) else {
        return out;
    };
    let Ok(detections) = landmarker.detect(frame.width, frame.height, &frame.color) else {
        return out;
    };
    let Some(detection) = detections.first() else {
        return out;
    };
    placements(&frame, detection)
}

pub(crate) type Placements = HashMap<bool, HandPlacement>;
pub(crate) fn placements(frame: &crate::face_shot::FaceFrame, detection: &crate::pose_detect::detect::PoseDetection) -> Placements {
    let mut out=HashMap::new();
    for (left, (wrist_index, index_index, pinky_index)) in [
        (
            true,
            (
                mapping::index::WRIST_L,
                mapping::index::INDEX_L,
                mapping::index::PINKY_L,
            ),
        ),
        (
            false,
            (
                mapping::index::WRIST_R,
                mapping::index::INDEX_R,
                mapping::index::PINKY_R,
            ),
        ),
    ] {
        let point = |index: usize| {
            detection
                .landmarks
                .get(index)
                .and_then(|landmark| backproject_sha(frame, landmark))
        };
        let (Some(wrist), Some(index_finger), Some(pinky)) =
            (point(wrist_index), point(index_index), point(pinky_index))
        else {
            continue;
        };
        // 掌心往腕侧收一点：指尖比掌心宽长得多，球心落在掌心才拍得全。
        // 只取中心不取手宽：全身图里手部只有几十像素宽，index 与 pinky 的
        // 间距差一个像素就是 12% 的手宽，按它定取景半径会把手切掉。
        let center = (index_finger + pinky) * 0.5;
        let center = center.lerp(wrist, 0.25);
        out.insert(left, HandPlacement {
            center: sha_to_glb(center),
            wrist,
            index: index_finger,
            pinky,
            reliable: [wrist_index, index_index, pinky_index].iter().all(|&i| {
                let point = &detection.landmarks[i];
                point.visibility.unwrap_or(1.0) >= 0.5 && point.presence.unwrap_or(1.0) >= 0.5
            }),
        });
    }
    out
}

/// 一只手在渲染空间（GLB Y-up）里的取景参数：`(center, radius)`。
///
/// `--bake-hands` 与 `--finger-pose` 共用同一套取景，出图与检测看到的画面
/// 一致，验收图不会因为机位不同而"看起来不一样"。
pub fn hand_frame(
    body_positions: &[Vec3],
    skeleton: &DraftSkeleton,
    left: bool,
) -> Option<(Vec3, f32)> {
    let bounds = hand_box(body_positions, skeleton, left)?;
    Some((sha_to_glb(bounds.center()), bounds.radius()))
}

/// 一次视角探测要用的东西。
struct ProbeContext<'a> {
    renderer: &'a mut GpuRenderer,
    model_path: &'a Path,
    /// 只画主体身体部件：手指/五官/头发都不进图。
    body_node: &'a str,
    task_path: &'a Path,
    /// 手部区域的网格顶点：用来量指链贴不贴在网格上。
    hand_region: &'a [Vec3],
    /// 取景中心与半径（GLB 空间）。
    center: Vec3,
    radius: f32,
    out_dir: Option<&'a Path>,
}

/// 探测一个视角：渲染 → 检测 → 深度回投影 → 打分。
///
/// 返回 `None` 表示这个视角没检测到手（换下一个视角）。
fn probe_view(
    ctx: &mut ProbeContext<'_>,
    side: &str,
    yaw: f32,
    pitch: f32,
) -> Result<Option<BakeCandidate>> {
    let mut options = FaceShotOptions {
        include: vec![ctx.body_node.to_string()],
        all: false,
        with_hair: false,
        verbose: false,
        width: SHOT_SIZE,
        height: SHOT_SIZE,
        yaw,
        pitch,
        margin: 1.15,
        frame_center: Some(ctx.center),
        frame_radius: Some(ctx.radius),
        ..FaceShotOptions::default()
    };
    options.out_png = PathBuf::from("hand_bake.png");
    let frame = render_face_frame_with(ctx.renderer, ctx.model_path, &options, None)
        .with_context(|| format!("failed to render {side} hand at yaw {yaw} pitch {pitch}"))?;
    let detection =
        hand_landmarker::detect_rgba(frame.width, frame.height, &frame.color, ctx.task_path)?;
    if detection.landmarks.len() < hand_bones::POINT_COUNT {
        println!(
            "  yaw {yaw:>4} pitch {pitch:>4}: no hand ({}/{}) — trying next view",
            detection.landmarks.len(),
            hand_bones::POINT_COUNT
        );
        return Ok(None);
    }
    let Some(points) = hand_bones::backproject_hand(&frame, &detection.landmarks) else {
        println!("  yaw {yaw:>4} pitch {pitch:>4}: a landmark fell on background");
        return Ok(None);
    };
    let quality = detection_quality(&detection);
    let deviation = world_deviation(&points, &detection.world);
    let coverage = geometry::chain_coverage(&points.points, ctx.hand_region);
    let fit = geometry::chain_fit(&points.points, ctx.hand_region);
    println!(
        "  yaw {yaw:>4} pitch {pitch:>4}: {} points, handedness {:?} {:.3}, quality {quality:.3}, world Δ {:?}, 贴合 {coverage:.2}, 离网格 {fit:.3}",
        detection.landmarks.len(),
        detection.handedness,
        detection.handedness_score.unwrap_or(0.0),
        deviation.map(|value| format!("{value:.3}")).unwrap_or_else(|| "n/a".to_string()),
    );
    if let Some(dir) = ctx.out_dir {
        std::fs::create_dir_all(dir).with_context(|| format!("failed to create {}", dir.display()))?;
        let path = dir.join(format!("bake_{side}_y{}_p{}.png", yaw as i32, pitch as i32));
        let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.color.clone())
            .context("rendered frame does not match the requested size")?;
        image
            .save(&path)
            .with_context(|| format!("failed to write {}", path.display()))?;
        println!("  render -> {}", path.display());
    }
    Ok(Some(BakeCandidate {
        points,
        handedness: detection.handedness.clone().unwrap_or_default(),
        handedness_score: detection.handedness_score,
        quality,
        yaw,
        pitch,
        world_deviation: deviation,
        coverage,
        fit,
    }))
}

/// 在各视角的结果里挑一个：贴合网格最好的那条优先。
///
/// 贴合度第一：指链真的压在网格的手指上，指骨才拿得到顶点权重。
/// 贴合度一样时看骨段比例偏差，再看检测质量。
fn pick_candidate(
    accepted: Vec<BakeCandidate>,
    mismatched: Vec<BakeCandidate>,
) -> Option<BakeCandidate> {
    let best = |left: &BakeCandidate, right: &BakeCandidate| {
        // 骨段比例偏差小的优先：偏差大说明机位太斜，手指被拍扁了。
        left.coverage.total_cmp(&right.coverage).then_with(|| {
            match (left.world_deviation, right.world_deviation) {
                (Some(a), Some(b)) => b.total_cmp(&a),
                (Some(_), None) => std::cmp::Ordering::Greater,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (None, None) => left.quality.total_cmp(&right.quality),
            }
        })
    };
    if let Some(candidate) = accepted.into_iter().max_by(best) {
        return Some(candidate);
    }
    if mismatched.is_empty() {
        return None;
    }
    eprintln!(
        "  warning: every view reported a mismatched handedness; using the best-scoring detection without mirroring"
    );
    mismatched.into_iter().max_by(best)
}
/// 一次烘焙：返回两只手的关节 + 每个视角的检测记录。
pub fn run(
    model_path: &Path,
    task_path: &Path,
    out_dir: Option<PathBuf>,
) -> Result<()> {
    crate::runtime::configure_mediapipe()?;
    let loaded = load_glb(model_path)
        .with_context(|| format!("failed to load {}", model_path.display()))?;
    let signature = hand_bones::vertex_signature(&loaded.body_mesh.positions);
    let mut set = HandJointSet {
        left: None,
        right: None,
        source: "mediapipe".to_string(),
        note: String::new(),
    };
    let mut records: Vec<(String, Option<String>, Option<f32>, f32, f32)> = Vec::new();
    let mut failures: Vec<String> = Vec::new();

    // 一个渲染器走完全程：贴图解码与管线创建只付一次，视角切换只重画。
    let mut renderer = make_renderer(model_path, SHOT_SIZE, SHOT_SIZE)?;
    // 先用 MediaPipe 人体检测把两只手定位出来，再决定每只手怎么取景。
    let placements = detect_hand_placement(&loaded, &mut renderer);
    // 只画主体身体部件：手指/五官/头发都不进图。
    let body_node = loaded
        .parts
        .iter()
        .find(|part| part.is_body)
        .context("缺少主体")?
        .node
        .clone();

    for (left, side) in [(true, "left"), (false, "right")] {
        // 取景半径来自几何（手掌到指尖的实际长度），中心优先用人体检测
        // 定位出来的掌心——几何包围盒会把前臂一起包进去，中心会偏。
        let Some(bounds) = hand_box(&loaded.body_mesh.positions, &loaded.skeleton, left)
        else {
            failures.push(format!("{side}: no hand geometry beyond the wrist"));
            continue;
        };
        let region = geometry::hand_region(&loaded.body_mesh.positions, bounds.wrist, left);
        let (center_glb, source) = match placements.get(&left) {
            Some(placement) => (placement.center, "pose 定位"),
            None => (sha_to_glb(bounds.center()), "几何包围盒"),
        };
        // 取景半径按手部实际大小算：框太大手只占一小块，MediaPipe 的点
        // 容易落在轮廓外的背景上；框太小又会切掉指尖。
        let radius = framing_radius(&region, glb_to_sha(center_glb));
        println!(
            "{side} hand frame: glb center ({:+.4},{:+.4},{:+.4}) radius {radius:.4}（{source}）",
            center_glb.x,
            center_glb.y,
            center_glb.z
        );
        let mut ctx = ProbeContext {
            renderer: &mut renderer,
            model_path,
            body_node: &body_node,
            task_path,
            hand_region: &region,
            center: center_glb,
            radius,
            out_dir: out_dir.as_deref(),
        };
        let mut accepted: Vec<BakeCandidate> = Vec::new();
        let mut mismatched: Vec<BakeCandidate> = Vec::new();
        let expected = if left { "Left" } else { "Right" };
        for (yaw, pitch) in view_candidates(bounds.palm_axes) {
            let Some(candidate) = probe_view(&mut ctx, side, yaw, pitch)? else {
                continue;
            };
            // 标签不符的视角不作为首选，但全部视角都不符时仍用它兜底：
            // 姿态/深度线索比 MediaPipe 的左右标签更可信，翻转坐标会整体镜像错位。
            if !candidate.handedness.is_empty()
                && !candidate.handedness.eq_ignore_ascii_case(expected)
            {
                eprintln!(
                    "  warning: {side} yaw {yaw} pitch {pitch}: handedness {} != {expected}, trying other views",
                    candidate.handedness
                );
                mismatched.push(candidate);
                continue;
            }
            if let Some(deviation) = candidate.world_deviation {
                if deviation > WORLD_CHECK_WARN {
                    eprintln!(
                        "  warning: {side} yaw {yaw} pitch {pitch}: world/backprojection bone ratios differ by {:.1}%",
                        deviation * 100.0
                    );
                }
            }
            // 命中即用：左右标签对得上才收，最后按贴合度挑一条。
            accepted.push(candidate);
        }
        let chosen = pick_candidate(accepted, mismatched);
        match chosen {
            Some(candidate) => {
                println!(
                    "  selected yaw {} pitch {} (quality {:.3}, world Δ {:?})",
                    candidate.yaw,
                    candidate.pitch,
                    candidate.quality,
                    candidate
                        .world_deviation
                        .map(|value| format!("{value:.3}"))
                        .unwrap_or_else(|| "n/a".to_string()),
                );
                records.push((
                    side.to_string(),
                    Some(candidate.handedness),
                    candidate.handedness_score,
                    candidate.yaw,
                    candidate.pitch,
                ));
                if left {
                    set.left = Some(candidate.points);
                } else {
                    set.right = Some(candidate.points);
                }
            }
            None => failures.push(format!("{side}: no view produced 21 landmarks")),
        }
    }

    // The ARP dorsal capture uses the bundled task. Never substitute it for
    // a caller's custom task or replace a side already found by the probe.
    let missing = [set.left.is_none(), set.right.is_none()];
    if missing.contains(&true)
        && runtime::resource("runtime/models/hand_landmarker.task").is_ok_and(|p| p == task_path)
    {
        let (results, _, _) = super::capture::automatic_with_renderer(
            model_path, renderer, loaded, missing, Some(placements),
        );
        failures.clear();
        for (i, result) in results.into_iter().enumerate() {
            if !missing[i] { continue; }
            let side = ["left", "right"][i];
            match result {
                Ok(points) => {
                    let slot = if i == 0 { &mut set.left } else { &mut set.right };
                    *slot = Some(HandPoints { points });
                    println!("{side}: ARP dorsal capture recovered 21 landmarks");
                }
                Err(error) => failures.push(format!("{side}: ARP dorsal capture failed: {error:#}")),
            }
        }
    }
    if set.is_empty() {
        bail!("no hand detected: {}", failures.join("; "));
    }
    let path = hand_bones::save_sidecar(model_path, signature, &set, records)?;
    println!("hand sidecar -> {}", path.display());
    for (side, points) in [("left", set.left.as_ref()), ("right", set.right.as_ref())] {
        if let Some(points) = points {
            print!("{}", hand_bones::format_points(side, points));
        }
    }
    for failure in &failures {
        eprintln!("incomplete: {failure}");
    }
    println!(
        "baked {} finger bones ({} hands), run --check to verify the ARP rig",
        set.bone_count(),
        set.side_count()
    );
    Ok(())
}

/// 只印出 sidecar 内容（不渲染）：核对缓存用。
pub fn print_sidecar(model_path: &Path) -> Result<()> {
    let loaded = load_glb(model_path)
        .with_context(|| format!("failed to load {}", model_path.display()))?;
    let signature = hand_bones::vertex_signature(&loaded.body_mesh.positions);
    let (set, note) = hand_bones::load_sidecar(model_path, signature);
    println!("{note}");
    match set {
        Some(set) => {
            println!("{} hands, {} finger bones", set.side_count(), set.bone_count());
            for (side, points) in [("left", set.left.as_ref()), ("right", set.right.as_ref())] {
                if let Some(points) = points {
                    print!("{}", hand_bones::format_points(side, points));
                }
            }
            Ok(())
        }
        None => bail!("no usable hand sidecar for {}", model_path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_combines_landmark_and_handedness_confidence() {
        let detection = hand_landmarker::HandDetection {
            handedness: Some("Left".to_string()),
            handedness_score: Some(0.8),
            landmarks: vec![
                hand_landmarker::HandLandmark {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    visibility: None,
                    presence: Some(1.0),
                },
                hand_landmarker::HandLandmark {
                    x: 0.5,
                    y: 0.5,
                    z: 0.0,
                    visibility: Some(0.0),
                    presence: None,
                },
            ],
            world: Vec::new(),
        };
        assert!((detection_quality(&detection) - 0.575).abs() < 1e-5);
    }

    #[test]
    fn world_check_ignores_uniform_scale() {
        let points = HandPoints {
            points: std::array::from_fn(|index| {
                let index = index as f32;
                Vec3::new(index * 0.01, index.sin() * 0.02, index.cos() * 0.02)
            }),
        };
        let world: Vec<Vec3> = points.points.iter().map(|point| *point * 2.0).collect();
        let deviation = world_deviation(&points, &world).expect("world landmarks are present");
        assert!(deviation < 1e-4, "uniform scale changed the ratio: {deviation}");
        assert!(world_deviation(&points, &[]).is_none());
    }
}
