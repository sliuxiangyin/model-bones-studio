//! 从一次人体检测产出 SHA 26 个必需地标的**候选点**。
//!
//! 候选点不是最终骨架：置信度低的点必须人工确认（见 P1 标注流程）。这里
//! 只做"检测 → 语义映射 → 构造中轴点"，不做任何左右翻转或镜像假设——
//! Pose 的 `left_*` 语义与 SHA 角色左右的对应关系必须实机校验后再写死。

use glam::Vec3;

use crate::face_shot::FaceFrame;

use super::backproject::{backproject_sha, glb_to_sha};
use super::detect::PoseDetection;
use super::mapping;

/// 一个候选关节点。
#[derive(Clone, Debug)]
pub struct ShaCandidate {
    /// SHA 地标 id（如 `shoulder_l`）。
    pub id: &'static str,
    /// SHA 空间位置。
    pub position: Vec3,
    /// 0..1 的置信度；派生点按来源点折算。
    pub confidence: f32,
    /// 派生点（插值或构造出来的，不是直接检测到的）。
    pub derived: bool,
}

/// 可见度低于此值的点视为不可信。
pub const MIN_VISIBILITY: f32 = 0.5;

/// 构造候选点。
///
/// `body_height` 是 SHA 空间的身体高度（脚底到头顶），用于根点落地与头部
/// 偏移的尺度。
pub fn build_candidates(
    frame: &FaceFrame,
    detection: &PoseDetection,
    body_height: f32,
) -> Vec<ShaCandidate> {
    let mut out: Vec<ShaCandidate> = Vec::new();

    // --- 直接检测到的点 ---
    for (index, id) in mapping::DIRECT_SHA_MAP {
        if let Some(candidate) = direct(frame, detection, index, id) {
            out.push(candidate);
        }
    }
    // 指尖：食指与小鱼指的中点（SHA 只要一个 hand_tip 参考点）。
    if let Some(candidate) = hand_tip(frame, detection, true) {
        out.push(candidate);
    }
    if let Some(candidate) = hand_tip(frame, detection, false) {
        out.push(candidate);
    }



    // --- 中轴与派生点 ---
    let shoulder_mid = midpoint(&find(&out, "shoulder_l"), &find(&out, "shoulder_r"));
    let hip_mid = midpoint(&find(&out, "hip_l"), &find(&out, "hip_r"));

    if let Some((point, confidence)) = hip_mid {
        out.push(ShaCandidate { id: "pelvis", position: point, confidence, derived: true });
    }
    if let (Some((hip, hip_conf)), Some((shoulder, shoulder_conf))) = (hip_mid, shoulder_mid) {
        // 脊柱三段按髋→肩的比例插值；比例待实机标定（见蓝图 §12）。
        for (id, ratio) in [("spine_01", 0.25_f32), ("spine_02", 0.50), ("chest", 0.80)] {
            out.push(ShaCandidate {
                id,
                position: hip.lerp(shoulder, ratio),
                confidence: hip_conf.min(shoulder_conf),
                derived: true,
            });
        }
    }
    // 头部：优先用双耳中点（耳位接近颅底），没有耳朵就退到鼻点。
    // 没有耳朵时用鼻点下移一点：SHA 的 head 点接近颅底，而鼻点偏高。
    let head_base = ear_midpoint(frame, detection).or_else(|| {
        direct_point(frame, detection, mapping::index::NOSE)
            .map(|nose| (nose - Vec3::Z * (0.05 * body_height), 0.4))
    });
    if let Some((head, head_conf)) = head_base {
        // neck 在肩与头之间：肩越高、头越近，颈点越靠近头。
        if let Some((shoulder, shoulder_conf)) = shoulder_mid {
            out.push(ShaCandidate {
                id: "neck",
                position: shoulder.lerp(head, 0.55),
                confidence: shoulder_conf.min(head_conf),
                derived: true,
            });
        }
        out.push(ShaCandidate { id: "head", position: head, confidence: head_conf, derived: true });
    }
    // root：双脚中点落地到身体最低面（非变形控制点，不参与蒙皮）。
    if let (Some((ankle_l, _)), Some((ankle_r, _))) =
        (find(&out, "ankle_l"), find(&out, "ankle_r"))
    {
        let ground = ground_level(frame);
        let mut root = (ankle_l + ankle_r) * 0.5;
        root.z = ground;
        out.push(ShaCandidate { id: "root", position: root, confidence: 0.5, derived: true });
    }
    out
}

/// 一个直接检测点的候选。
fn direct(
    frame: &FaceFrame,
    detection: &PoseDetection,
    index: usize,
    id: &'static str,
) -> Option<ShaCandidate> {
    let point = direct_point(frame, detection, index)?;
    let confidence = detection
        .landmarks
        .get(index)
        .and_then(|landmark| landmark.visibility)
        .unwrap_or(0.0);
    Some(ShaCandidate { id, position: point, confidence, derived: false })
}

/// 直接检测点的 SHA 空间位置。
fn direct_point(
    frame: &FaceFrame,
    detection: &PoseDetection,
    index: usize,
) -> Option<Vec3> {
    let landmark = detection.landmarks.get(index)?;
    backproject_sha(frame, landmark)
}

/// 指尖参考点：食指与小鱼指的中点。
fn hand_tip(
    frame: &FaceFrame,
    detection: &PoseDetection,
    left: bool,
) -> Option<ShaCandidate> {
    use super::mapping::index;
    let (index_finger, pinky) = if left {
        (index::INDEX_L, index::PINKY_L)
    } else {
        (index::INDEX_R, index::PINKY_R)
    };
    let finger = direct_point(frame, detection, index_finger)?;
    let pinky_point = direct_point(frame, detection, pinky)?;
    let visibility = |index: usize| {
        detection
            .landmarks
            .get(index)
            .and_then(|landmark| landmark.visibility)
            .unwrap_or(0.0)
    };
    Some(ShaCandidate {
        id: if left { "hand_tip_l" } else { "hand_tip_r" },
        position: (finger + pinky_point) * 0.5,
        confidence: visibility(index_finger).min(visibility(pinky)),
        derived: true,
    })
}

/// 双耳中点，作为头部基准（接近颅底）。
fn ear_midpoint(frame: &FaceFrame, detection: &PoseDetection) -> Option<(Vec3, f32)> {
    use super::mapping::index;
    let left = direct_point(frame, detection, index::EAR_L)?;
    let right = direct_point(frame, detection, index::EAR_R)?;
    let visibility = |index: usize| {
        detection
            .landmarks
            .get(index)
            .and_then(|landmark| landmark.visibility)
            .unwrap_or(0.0)
    };
    Some((
        (left + right) * 0.5,
        visibility(index::EAR_L).min(visibility(index::EAR_R)),
    ))
}

/// 身体最低面（SHA 空间的地面高度）。
fn ground_level(frame: &FaceFrame) -> f32 {
    frame
        .part_bounds
        .iter()
        .map(|(_, _, _, min, max)| glb_to_sha(*min).z.min(glb_to_sha(*max).z))
        .fold(f32::INFINITY, f32::min)
}

/// 找出一个候选点。
fn find(candidates: &[ShaCandidate], id: &str) -> Option<(Vec3, f32)> {
    candidates
        .iter()
        .find(|candidate| candidate.id == id)
        .map(|candidate| (candidate.position, candidate.confidence))
}

/// 两个点的中点与最小置信度。
fn midpoint(
    left: &Option<(Vec3, f32)>,
    right: &Option<(Vec3, f32)>,
) -> Option<(Vec3, f32)> {
    match (left, right) {
        (Some((left, left_conf)), Some((right, right_conf))) => {
            Some(((left + right) * 0.5, (*left_conf).min(*right_conf)))
        }
        _ => None,
    }
}
