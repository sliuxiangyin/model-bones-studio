//! 人体合理性校验：拒绝不可信的检测结果。
//!
//! MediaPipe 的先验是"真实人体"，对风格化角色会误检（把裙摆当腿、把头发
//! 当头）。校验不过时**整组拒绝**并保留原候选，不能拿坏结果去生成骨架。

use std::collections::BTreeMap;

use glam::Vec3;

use super::candidates::ShaCandidate;

/// 校验结论。
#[derive(Clone, Debug)]
pub enum Verdict {
    /// 通过。
    Ok,
    /// 不通过，附带原因（面向用户的中文短句）。
    Rejected(Vec<String>),
}

/// 肢体长度比容差：同侧两段的相对差上限。
pub const SYMMETRY_TOLERANCE: f32 = 0.35;
/// 骨段单调性容差：相邻关节在竖直方向上允许的最大回退比例。
pub const MONOTONIC_TOLERANCE: f32 = 0.02;

/// 校验一组候选点。
pub fn check(candidates: &[ShaCandidate]) -> Verdict {
    let map: BTreeMap<&str, &ShaCandidate> =
        candidates.iter().map(|candidate| (candidate.id, candidate)).collect();
    let mut problems: Vec<String> = Vec::new();

    // 1) 必要点是否齐了。
    for id in REQUIRED {
        if !map.contains_key(id) {
            problems.push(format!("缺少关键点 {id}"));
        }
    }
    if !problems.is_empty() {
        return Verdict::Rejected(problems);
    }

    // 2) 竖直方向单调：髋 → 膝 → 踝，脚踝不应高于膝盖。
    for (side, upper, lower) in [("l", "knee_l", "ankle_l"), ("r", "knee_r", "ankle_r")] {
        if let (Some(upper), Some(lower)) = (map.get(upper), map.get(lower)) {
            let height = (upper.position.z - lower.position.z).abs().max(1e-5);
            if lower.position.z > upper.position.z + height * MONOTONIC_TOLERANCE {
                problems.push(format!("{side} 侧踝高于膝，检测可能错位"));
            }
        }
    }
    // 头应高于肩。
    if let (Some(head), Some(chest)) = (map.get("head"), map.get("chest")) {
        if head.position.z <= chest.position.z {
            problems.push("头部不高于胸腔，检测可能错位".to_string());
        }
    }

    // 3) 左右对称：同名骨段的长度差。
    for (from_l, from_r, to_l, to_r, label) in [
        ("shoulder_l", "shoulder_r", "elbow_l", "elbow_r", "上臂"),
        ("elbow_l", "elbow_r", "wrist_l", "wrist_r", "前臂"),
        ("hip_l", "hip_r", "knee_l", "knee_r", "大腿"),
        ("knee_l", "knee_r", "ankle_l", "ankle_r", "小腿"),
    ] {
        let segment = |a: &str, b: &str| -> Option<f32> {
            match (map.get(a), map.get(b)) {
                (Some(a), Some(b)) => Some(a.position.distance(b.position)),
                _ => None,
            }
        };
        if let (Some(left), Some(right)) = (segment(from_l, to_l), segment(from_r, to_r)) {
            let span = left.max(right).max(1e-5);
            if (left - right).abs() / span > SYMMETRY_TOLERANCE {
                problems.push(format!("{label}左右长度差过大，检测可能错位"));
            }
        }
    }

    if problems.is_empty() {
        Verdict::Ok
    } else {
        Verdict::Rejected(problems)
    }
}

/// 必须存在的 SHA 地标。
pub const REQUIRED: [&str; 23] = [
    "root",
    "pelvis",
    "spine_01",
    "spine_02",
    "chest",
    "neck",
    "head",
    "shoulder_l",
    "shoulder_r",
    "elbow_l",
    "elbow_r",
    "wrist_l",
    "wrist_r",
    "hip_l",
    "hip_r",
    "knee_l",
    "knee_r",
    "ankle_l",
    "ankle_r",
    "toe_l",
    "toe_r",
    "hand_tip_l",
    "hand_tip_r",
];

/// 供调试：两点距离。
pub fn distance(a: Vec3, b: Vec3) -> f32 {
    a.distance(b)
}

/// Points whose visibility is too low to trust on their own.
///
/// These are warnings, not failures: the point is still written, the user
/// just has to look at it.
pub fn weak_points(candidates: &[ShaCandidate]) -> Vec<&str> {
    candidates
        .iter()
        .filter(|candidate| candidate.confidence < super::candidates::MIN_VISIBILITY)
        .map(|candidate| candidate.id)
        .collect()
}
