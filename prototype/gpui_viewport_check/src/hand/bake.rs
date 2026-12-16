//! P2-7 手部关节烘焙：离屏渲染两只手的手背图 → MediaPipe 21 点 → 深度回投影
//! → 写 `<模型名>_hand_joints.json`。
//!
//! 这个命令是 `load_glb` 的唯一上游：它把需要 GPU 的那一步（渲染 + 检测）从
//! 加载路径里摘出来，跑一次、落盘、之后 GUI 与 headless 检查都读同一份坐标。
//!
//! 取景：只画身体节点（指头/五官/头发都不进图），用实测的手部包围盒显式取景
//! `--center/--radius` 那套逻辑，而不是自动包围盒——整只手只占身体框的一小块。

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use glam::Vec3;

use crate::config::BoneName;
use crate::face_shot::{FaceShotOptions, render_face_frame};
use crate::hand_bones::{self, HandJointSet, HandPoints};
use crate::hand_landmarker;
use crate::loader::load_glb;
use crate::skeleton::DraftSkeleton;

/// 手背视角的候选 (yaw, pitch)：先试实测检出的手背侧，再试其它朝向。
/// 本资产在 +90 一侧检出 18/18、真正的掌面严格阈值 0/8，所以烘焙取手背；
/// 两侧都试是为了在手掌朝向不同的资产上不至于 0 检出。所有候选都评估完再按
/// landmark 置信度择优，不在第一个命中处 `break`。
const VIEW_CANDIDATES: [(f32, f32); 4] = [(0.0, 90.0), (0.0, -90.0), (0.0, 60.0), (0.0, -60.0)];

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
fn hand_box(positions: &[Vec3], skeleton: &DraftSkeleton, left: bool) -> Option<HandBox> {
    let wrist_name = if left { BoneName::HandL.as_str() } else { BoneName::HandR.as_str() };
    let wrist = skeleton.bone(wrist_name)?.head;
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut count = 0_usize;
    for point in positions {
        let beyond = if left { point.x >= wrist.x - 0.03 } else { point.x <= wrist.x + 0.03 };
        if !beyond || point.distance(wrist) > 0.6 {
            continue;
        }
        min = min.min(*point);
        max = max.max(*point);
        count += 1;
    }
    (count >= 64).then_some(HandBox { min, max })
}

/// SHA → GLB 场景空间（渲染器用的是 GLB 的 Y-up 坐标系）。
fn sha_to_glb(point: Vec3) -> Vec3 {
    Vec3::new(point.x, point.z, -point.y)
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

    for (left, side) in [(true, "left"), (false, "right")] {
        let Some(bounds) = hand_box(&loaded.body_mesh.positions, &loaded.skeleton, left) else {
            failures.push(format!("{side}: no hand geometry beyond the wrist"));
            continue;
        };
        let center_glb = sha_to_glb(bounds.center());
        let radius = bounds.radius();
        println!(
            "{side} hand box: sha center ({:+.4},{:+.4},{:+.4}) radius {radius:.4}",
            bounds.center().x,
            bounds.center().y,
            bounds.center().z
        );
        let mut candidates: Vec<BakeCandidate> = Vec::new();
        let mut mismatched: Vec<BakeCandidate> = Vec::new();
        let expected = if left { "Left" } else { "Right" };
        for (yaw, pitch) in VIEW_CANDIDATES {
            let mut options = FaceShotOptions {
                include: vec![loaded.parts.iter().find(|part| part.is_body).context("缺少主体")?.node.clone()],
                all: false,
                with_hair: false,
                verbose: false,
                width: 1024,
                height: 1024,
                yaw,
                pitch,
                margin: 1.15,
                frame_center: Some(center_glb),
                frame_radius: Some(radius),
                ..FaceShotOptions::default()
            };
            options.out_png = PathBuf::from("hand_bake.png");
            let frame = render_face_frame(model_path, &options, None)
                .with_context(|| format!("failed to render {side} hand at yaw {yaw} pitch {pitch}"))?;
            let detection = hand_landmarker::detect_rgba(
                frame.width,
                frame.height,
                &frame.color,
                task_path,
            )?;
            if detection.landmarks.len() < hand_bones::POINT_COUNT {
                println!(
                    "  yaw {yaw:>4} pitch {pitch:>4}: no hand ({}/{}) — trying next view",
                    detection.landmarks.len(),
                    hand_bones::POINT_COUNT
                );
                continue;
            }
            let Some(points) = hand_bones::backproject_hand(&frame, &detection.landmarks) else {
                println!("  yaw {yaw:>4} pitch {pitch:>4}: a landmark fell on background");
                continue;
            };
            let quality = detection_quality(&detection);
            let deviation = world_deviation(&points, &detection.world);
            println!(
                "  yaw {yaw:>4} pitch {pitch:>4}: {} points, handedness {:?} {:.3}, quality {quality:.3}, world Δ {:?}",
                detection.landmarks.len(),
                detection.handedness,
                detection.handedness_score.unwrap_or(0.0),
                deviation.map(|value| format!("{value:.3}")).unwrap_or_else(|| "n/a".to_string()),
            );
            if let Some(deviation) = deviation {
                if deviation > WORLD_CHECK_WARN {
                    eprintln!(
                        "  warning: {side} yaw {yaw} pitch {pitch}: world/backprojection bone ratios differ by {:.1}%",
                        deviation * 100.0
                    );
                }
            }
            if let Some(dir) = out_dir.as_ref() {
                std::fs::create_dir_all(dir)
                    .with_context(|| format!("failed to create {}", dir.display()))?;
                let path = dir.join(format!("bake_{side}_y{}_p{}.png", yaw as i32, pitch as i32));
                let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.color.clone())
                    .context("rendered frame does not match the requested size")?;
                image
                    .save(&path)
                    .with_context(|| format!("failed to write {}", path.display()))?;
                println!("  render -> {}", path.display());
            }
            let handedness = detection.handedness.clone().unwrap_or_default();
            let candidate = BakeCandidate {
                points,
                handedness,
                handedness_score: detection.handedness_score,
                quality,
                yaw,
                pitch,
                world_deviation: deviation,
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
            } else {
                candidates.push(candidate);
            }
        }
        let best = |left: &BakeCandidate, right: &BakeCandidate| {
            left.quality.total_cmp(&right.quality)
        };
        let chosen = candidates.into_iter().max_by(best).or_else(|| {
            if mismatched.is_empty() {
                return None;
            }
            eprintln!(
                "  warning: {side} hand: every view reported a mismatched handedness; using the best-scoring detection without mirroring"
            );
            mismatched.into_iter().max_by(best)
        });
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
        "baked {} finger bones ({} hands); re-run --check to regenerate the rig with SHA 1.2",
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