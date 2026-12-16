//! SHA skeleton structure checks.

use std::collections::HashMap;

use glam::Vec3;

use crate::config::BoneName;
use crate::landmarks::LandmarkCandidate;

use super::specs::{bone_specs, head_landmark_id, mirror_name, BoneSpec};
use super::types::{DraftSkeleton, SkeletonBone};

pub struct StructureCheck {
    pub label: &'static str,
    pub passed: bool,
    pub detail: String,
    pub errors: Vec<String>,
}

pub struct StructureReport {
    pub checks: Vec<StructureCheck>,
}

/// 有意偏离 landmark 的骨头：(骨名, 允许偏移, 原因)。
///
/// landmark 只说明"眼球大概在哪"，枢轴必须落在眼珠几何中心，否则转眼会打滑
/// （C3）。迁移是设计决定，所以按记录口径：偏移量写进报告，超容差才判失败。
const RELOCATED_PIVOTS: &[(&str, f32, &str)] = &[
    ("eye_l", 0.02, "C3：head 移到左眼珠包围盒中心"),
    ("eye_r", 0.02, "C3：head 移到右眼珠包围盒中心"),
];

impl StructureReport {
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|check| check.passed)
    }

    pub fn passed_count(&self) -> usize {
        self.checks.iter().filter(|check| check.passed).count()
    }
}

/// Structure checks from SHA V1.0 §8: required bones, parents, mirror
/// semantics, root traceability, non-zero lengths, orthonormal right-handed
/// local axes, deform flags, and bind-pose consistency with the landmarks.
pub fn check_structure(skeleton: &DraftSkeleton, landmarks: &[LandmarkCandidate]) -> StructureReport {
    let height = skeleton.character_height;
    let specs = bone_specs();
    let spec_map: HashMap<&str, &BoneSpec> =
        specs.iter().map(|spec| (spec.name.as_str(), spec)).collect();
    let bone_map: HashMap<&str, &SkeletonBone> =
        skeleton.bones.iter().map(|bone| (bone.name.as_str(), bone)).collect();
    let landmark_map: HashMap<&str, Vec3> =
        landmarks.iter().map(|lm| (lm.id, lm.position)).collect();
    let mut checks = Vec::new();

    // 1. Required bone names present and unique.
    //
    // 指骨是**有条件**的骨架成员：没有手部 21 点（sidecar 缺失/过期）时整组
    // 30 根都不生成，此时要求集也同步去掉它们，报告里注明"指骨未生成"。绝不
    // 用估算坐标凑数，也不让缺失的指骨把整体检查判成 pass。
    let has_fingers =
        skeleton.bones.iter().any(|bone| bone.name_id().is_some_and(BoneName::is_finger));
    let mut names: Vec<&str> = skeleton.bones.iter().map(|bone| bone.name.as_str()).collect();
    let unique = names.len() == names.iter().collect::<std::collections::BTreeSet<_>>().len();
    names.sort_unstable();
    let mut expected: Vec<&str> = specs
        .iter()
        .filter(|spec| has_fingers || !spec.name.is_finger())
        .map(|spec| spec.name.as_str())
        .collect();
    expected.sort_unstable();
    checks.push(StructureCheck {
        label: "required bones complete & unique",
        passed: unique && names == expected,
        detail: format!(
            "{} bones present, {} required{}",
            skeleton.bones.len(),
            expected.len(),
            if has_fingers {
                format!(
                    " (SHA 1.2, {} of them finger bones from hand landmarks)",
                    crate::skeleton::finger_bone_segments().len()
                )
            } else {
                " (fingers absent: no hand landmark sidecar)".to_string()
            }
        ),
        errors: if names == expected && unique {
            Vec::new()
        } else {
            vec![format!("expected [{}], found [{}]", expected.join(","), names.join(","))]
        },
    });

    // 2. Parent relationships match the frozen hierarchy.
    let mut parent_errors = Vec::new();
    for bone in &skeleton.bones {
        let expected_parent = spec_map
            .get(bone.name.as_str())
            .and_then(|spec| spec.parent.map(|parent| parent.as_str()));
        if bone.parent.as_deref() != expected_parent {
            parent_errors.push(format!(
                "{}: expected parent {expected_parent:?}, found {:?}",
                bone.name, bone.parent
            ));
        }
    }
    checks.push(StructureCheck {
        label: "parent hierarchy matches SHA Skeleton 1.2",
        passed: parent_errors.is_empty(),
        detail: "root → pelvis → spine → chest → neck → head plus limbs".to_string(),
        errors: parent_errors,
    });

    // 3. Left/right mirror pairs exist, mirror their parents, and sit on the
    //    correct character side with symmetric geometry.
    let mid = skeleton
        .bone(BoneName::Pelvis.as_str())
        .map(|bone| bone.head.x)
        .unwrap_or(0.0);
    let mut mirror_errors = Vec::new();
    let mut mirror_max_asymmetry = 0.0_f32;
    for base in BoneName::MIRROR_BASE_NAMES {
        let left_name = format!("{base}_l");
        let right_name = format!("{base}_r");
        let (Some(left), Some(right)) =
            (bone_map.get(left_name.as_str()), bone_map.get(right_name.as_str()))
        else {
            mirror_errors.push(format!("missing mirror pair {left_name}/{right_name}"));
            continue;
        };
        let expected_left_parent = right.parent.as_ref().map(|parent| mirror_name(parent));
        if left.parent != expected_left_parent {
            mirror_errors.push(format!(
                "{} parent {:?} does not mirror {} parent {:?}",
                left.name, left.parent, right.name, right.parent
            ));
        }
        let head_asymmetry =
            (Vec3::new(2.0 * mid - left.head.x, left.head.y, left.head.z) - right.head).length();
        let tail_asymmetry =
            (Vec3::new(2.0 * mid - left.tail.x, left.tail.y, left.tail.z) - right.tail).length();
        mirror_max_asymmetry = mirror_max_asymmetry.max(head_asymmetry).max(tail_asymmetry);
        if left.tail.x <= mid || right.tail.x >= mid {
            mirror_errors
                .push(format!("{}/{} tails not on the expected character sides", left.name, right.name));
        }
    }
    checks.push(StructureCheck {
        label: "left/right mirror semantics",
        passed: mirror_errors.is_empty() && mirror_max_asymmetry <= 0.02 * height,
        detail: format!(
            "{} pairs; max geometric asymmetry {:.4} (tolerance {:.4})",
            BoneName::MIRROR_BASE_NAMES.len(),
            mirror_max_asymmetry,
            0.02 * height
        ),
        errors: mirror_errors,
    });

    // 4. Every bone reaches root without cycles.
    let mut trace_errors = Vec::new();
    for bone in &skeleton.bones {
        let mut current = bone.name.as_str();
        let mut reached_root = current == BoneName::Root.as_str();
        let mut steps = 0;
        while !reached_root {
            steps += 1;
            if steps > skeleton.bones.len() {
                trace_errors.push(format!("{}: parent chain does not reach root", bone.name));
                break;
            }
            match bone_map.get(current).and_then(|bone| bone.parent.as_deref()) {
                Some(parent) => {
                    current = parent;
                    reached_root = current == BoneName::Root.as_str();
                }
                None => {
                    trace_errors
                        .push(format!("{}: chain ends at {current}, which has no parent", bone.name));
                    break;
                }
            }
        }
    }
    checks.push(StructureCheck {
        label: "all bones traceable to root",
        passed: trace_errors.is_empty(),
        detail: format!("{}/{} bones reach root", skeleton.bones.len(), BoneName::ALL.len()),
        errors: trace_errors,
    });

    // 5. Bone lengths are non-zero.
    let min_length = skeleton
        .bones
        .iter()
        .map(|bone| (bone.tail - bone.head).length())
        .fold(f32::INFINITY, f32::min);
    checks.push(StructureCheck {
        label: "bone lengths non-zero",
        passed: min_length > 1e-4 * height,
        detail: format!("min length {min_length:.4} (threshold {:.6})", 1e-4 * height),
        errors: Vec::new(),
    });

    // 6. Local axes are orthonormal and right-handed.
    let mut axes_errors = Vec::new();
    let mut max_axis_error = 0.0_f32;
    let mut min_determinant = f32::INFINITY;
    for bone in &skeleton.bones {
        let x = bone.axes.col(0);
        let y = bone.axes.col(1);
        let z = bone.axes.col(2);
        let error = (x.length() - 1.0)
            .abs()
            .max((y.length() - 1.0).abs())
            .max((z.length() - 1.0).abs())
            .max(x.dot(y).abs())
            .max(x.dot(z).abs())
            .max(y.dot(z).abs());
        max_axis_error = max_axis_error.max(error);
        let determinant = bone.axes.determinant();
        min_determinant = min_determinant.min(determinant);
        if error > 1e-4 || (determinant - 1.0).abs() > 1e-4 {
            axes_errors
                .push(format!("{}: orthogonality error {error:.2e}, determinant {determinant:.6}", bone.name));
        }
    }
    checks.push(StructureCheck {
        label: "local axes orthonormal & right-handed",
        passed: axes_errors.is_empty(),
        detail: format!("max error {max_axis_error:.2e}, min determinant {min_determinant:.6}"),
        errors: axes_errors,
    });

    // 7. Deform flags come from the frozen BoneName contract.
    let mut deform_errors = Vec::new();
    let deform_count = skeleton.bones.iter().filter(|bone| bone.deform).count();
    // 只在骨架里实际存在的骨才计入期望数（指骨缺失时整组都不该算）。
    let deform_expected = skeleton
        .bones
        .iter()
        .filter(|bone| spec_map.get(bone.name.as_str()).is_some_and(|spec| spec.name.deform()))
        .count();
    for bone in &skeleton.bones {
        if let Some(spec) = spec_map.get(bone.name.as_str()) {
            let expected = spec.name.deform();
            if bone.deform != expected {
                deform_errors
                    .push(format!("{}: deform {} expected {}", bone.name, bone.deform, expected));
            }
        }
    }
    checks.push(StructureCheck {
        label: "deform/control bone split",
        passed: deform_errors.is_empty() && deform_count == deform_expected,
        detail: format!(
            "{deform_count} deform bones (contract: {} of {}), {} control",
            BoneName::DEFORM.len(),
            BoneName::ALL.len(),
            skeleton.bones.len() - deform_count
        ),
        errors: deform_errors,
    });

    // 8. Bind pose heads match the landmark candidates exactly.
    //
    // 例外只有"有意迁移的枢轴"：landmark 给的是"眼球大概在哪"，绕它转转眼会
    // 打滑；C3 把两根眼球控制骨的 head 搬到眼珠包围盒中心。这不是漂移，所以
    // 按记录口径处理——列出偏移量并给容差，超过容差才算错。
    let mut bind_errors = Vec::new();
    let mut relocated: Vec<String> = Vec::new();
    for bone in &skeleton.bones {
        if let Some(id) = bone.name_id().and_then(head_landmark_id) {
            if let Some(expected) = landmark_map.get(id) {
                let offset = (bone.head - *expected).length();
                if let Some((_, tolerance, reason)) = RELOCATED_PIVOTS
                    .iter()
                    .find(|(name, _, _)| *name == bone.name)
                {
                    if offset > *tolerance {
                        bind_errors.push(format!(
                            "{}: 枢轴迁移 {offset:.4} 超出容差 {tolerance:.4}（{reason}）",
                            bone.name
                        ));
                    } else {
                        relocated.push(format!("{} 迁移 {offset:.4}", bone.name));
                    }
                    continue;
                }
                if offset > 1e-5 {
                    bind_errors.push(format!("{}: head does not match landmark {id}", bone.name));
                }
            } else {
                bind_errors.push(format!("{}: landmark {id} missing", bone.name));
            }
        }
    }
    let mut detail = String::from("landmark-headed bones sit on their candidates");
    if !relocated.is_empty() {
        detail.push_str(&format!(
            "（{} 个枢轴有意迁移：{}）",
            relocated.len(),
            relocated.join(" / ")
        ));
    }
    checks.push(StructureCheck {
        label: "bind pose matches landmarks",
        passed: bind_errors.is_empty(),
        detail,
        errors: bind_errors,
    });

    StructureReport { checks }
}
