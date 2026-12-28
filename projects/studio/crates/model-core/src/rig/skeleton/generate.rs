//! Draft rig generation: body, hands and facial bones.

use std::collections::HashMap;

use glam::{Mat3, Vec3};

use crate::config::{BoneName, PARALLEL_SNAP};
use crate::face_bones::FacialBoneSpec;
use crate::hand_bones::HandJointSet;
use crate::landmarks::LandmarkCandidate;

use super::specs::{bone_specs, head_landmark_id, AxisRule, CLAVICLE_NECK_BLEND, EYE_TAIL_FORWARD, FINGER_CHAIN, FINGER_BONES_LEFT, FINGER_BONES_RIGHT, HEAD_TAIL_LENGTH, JAW_HEAD_Y, JAW_HEAD_Z, REQUIRED_LANDMARKS, ROOT_TAIL_BACK, TOE_TAIL_RATIO};
use super::types::{DraftSkeleton, RigStatus, SkeletonBone};

pub fn generate_draft_skeleton(
    landmarks: &[LandmarkCandidate],
    height: f32,
    hands: Option<&HandJointSet>,
) -> Result<DraftSkeleton, String> {
    if !height.is_finite() || height <= 1e-3 {
        return Err(format!("invalid character height {height}"));
    }
    let map: HashMap<&str, Vec3> = landmarks.iter().map(|lm| (lm.id, lm.position)).collect();
    let missing = REQUIRED_LANDMARKS
        .iter()
        .filter(|id| !map.contains_key(**id))
        .copied()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!("missing landmarks: {}", missing.join(", ")));
    }

    let mut bones = Vec::with_capacity(BoneName::ALL.len());
    for spec in bone_specs() {
        // 面部骨在 landmark 流程里没有头尾来源，由 `append_facial_bones` 补入；
        // 指骨的头尾来自手部 21 点，由 `append_hand_bones` 补入。
        if matches!(
            spec.name,
            BoneName::LidUpperL | BoneName::LidUpperR | BoneName::BrowL | BoneName::BrowR
        ) || spec.name.is_finger()
        {
            continue;
        }
        let head = bone_head(spec.name, &map, height)?;
        let tail = bone_tail(spec.name, &map, height)?;
        let direction = tail - head;
        if direction.length() <= 1e-4 * height {
            return Err(format!("bone {} has near-zero length", spec.name.as_str()));
        }
        let axes = build_axes(spec.rule, direction);
        bones.push(SkeletonBone {
            name: spec.name.as_str().to_string(),
            parent: spec.parent.map(|parent| parent.as_str().to_string()),
            head,
            tail,
            deform: spec.name.deform(),
            axes,
        });
    }
    let mut skeleton = DraftSkeleton { status: RigStatus::Draft, bones, character_height: height };
    if let Some(hands) = hands {
        append_hand_bones(&mut skeleton, hands);
    }
    Ok(skeleton)
}

/// 把两只手的 15×2 根指骨补进骨架（SHA 1.2）。
///
/// * 头尾直接取 21 点：`thumb_01 = 点1→点2` … `pinky_03 = 点19→点20`。
/// * 局部轴用 `PalmHinge`：铰链轴 = 背侧法线 × 指骨方向，手掌翻过来铰链轴
///   跟着翻，不会像世界 Z 投影那样跑到指侧面。
/// * 同时把掌骨短截：`hand_l/r` 的末端改为中指掌指关节（点 9）。原来它一直
///   伸到指尖，整根掌骨会和指骨抢同一段顶点，指节屈伸就带不动指尖。
pub fn append_hand_bones(skeleton: &mut DraftSkeleton, hands: &HandJointSet) {
    // 每只手**各自**判背侧法线（拇指在掌侧 → 背侧是另一侧），不依赖另一只手。
    //
    // 旧实现是"拿左手法线镜像给右手"：只检测到右手时，参考法线退化成右手自己，
    // 镜像后与自身点积恒正、永远不翻转，右手就带着反向的铰链轴建骨——握拳变成
    // 往手背掰，而且 `--check` 的握拳探针照样能过（指尖到掌心的距离一样在缩）。
    // 拇指贴平在掌平面里、符号不可靠时，才退回另一只手的镜像。
    for left in [true, false] {
        let Some(points) = hands.get(left) else { continue };
        let dorsal_normal = match points.dorsal_normal() {
            Some(normal) => normal,
            None => {
                let other = if left { hands.right.as_ref() } else { hands.left.as_ref() };
                match other.and_then(|other| other.dorsal_normal().map(|n| (other, n))) {
                    Some((_, reference)) => {
                        // 极矢量按 x → -x 镜像；叉乘是伪矢量，镜像后反号，
                        // 所以拿自己的平面法线去和镜像后的参考比符号。
                        let mirrored = Vec3::new(-reference.x, reference.y, reference.z);
                        let own = points.plane_normal();
                        if own.dot(mirrored) < 0.0 { -own } else { own }
                    }
                    None => points.plane_normal(),
                }
            }
        };
        let hand_name =
            if left { BoneName::HandL.as_str() } else { BoneName::HandR.as_str() };
        if let Some(hand) = skeleton.bones.iter_mut().find(|bone| bone.name == hand_name) {
            let head = hand.head;
            let tail = points.middle_mcp();
            if (tail - head).length() > 1e-5 {
                hand.tail = tail;
                hand.axes = build_axes(AxisRule::UpProjection, tail - head);
            }
        }
        for (bone, (head_index, tail_index)) in
            finger_bones(left).iter().zip(FINGER_CHAIN.iter())
        {
            let head = points.point(*head_index);
            let tail = points.point(*tail_index);
            let direction = tail - head;
            if direction.length() <= 1e-6 {
                continue;
            }
            skeleton.bones.push(SkeletonBone {
                name: bone.as_str().to_string(),
                parent: bone.parent().map(|parent| parent.as_str().to_string()),
                head,
                tail,
                deform: bone.deform(),
                axes: build_finger_axes(direction, dorsal_normal),
            });
        }
    }
}

fn finger_bones(left: bool) -> &'static [BoneName; 15] {
    if left { &FINGER_BONES_LEFT } else { &FINGER_BONES_RIGHT }
}

/// 指骨局部坐标系：`+Y` 沿指骨，`+X` 是铰链轴（背侧法线 × 指骨方向），
/// `+Z = +X × +Y` 指向掌心。背侧法线退化（三点共线）时退回上投影。
fn build_finger_axes(direction: Vec3, dorsal_normal: Vec3) -> Mat3 {
    let y = direction.normalize();
    let mut x = dorsal_normal.cross(y);
    if x.length() < PARALLEL_SNAP {
        return build_axes(AxisRule::UpProjection, direction);
    }
    x = x.normalize();
    let z = x.cross(y);
    Mat3::from_cols(x, y, z)
}

/// 把推导出来的面部骨补进骨架（SHA 1.1）。
///
/// `lid_upper_l/r` 是控制骨：驱动独立睫毛网格，上睑皮肤靠顶点权重带。
/// `brow_l/r` 自 P2-6 起是变形骨：眉毛仍刚性挂接，但眉周头壳靠同一根骨的
/// 衰减带跟随；通用求解器撒出的眉骨权重会被规则清掉。
///
/// 父级一律是 `head`，局部轴用与其它面部骨一致的"上投影"规则。
pub fn append_facial_bones(skeleton: &mut DraftSkeleton, specs: &[FacialBoneSpec]) {
    for spec in specs {
        let direction = spec.tail - spec.head;
        if direction.length() <= 1e-6 {
            continue;
        }
        let axes = build_axes(AxisRule::UpProjection, direction);
        skeleton.bones.push(SkeletonBone {
            name: spec.name.as_str().to_string(),
            parent: Some(BoneName::Head.as_str().to_string()),
            head: spec.head,
            tail: spec.tail,
            deform: spec.name.deform(),
            axes,
        });
    }
}

fn landmark(map: &HashMap<&str, Vec3>, id: &str) -> Result<Vec3, String> {
    map.get(id).copied().ok_or_else(|| format!("missing landmark '{id}'"))
}

/// 把一根骨的**骨头**平移到 `head`，方向与长度保持不变，局部轴按骨重新算。
///
/// 用于把靠 landmark 估算出来的骨头校正到真实几何上：眼球骨原先落在
/// `center_x ± width*0.036` 的估算点，绕它转等于让眼珠在眼窝里打滑；挪到
/// 眼球包围盒中心后，旋转才是原地转。返回校正前后的位移量，`None` 表示骨不存在。
pub fn relocate_bone_head(skeleton: &mut DraftSkeleton, name: BoneName, head: Vec3) -> Option<f32> {
    let bone = skeleton
        .bones
        .iter_mut()
        .find(|bone| bone.name == name.as_str())?;
    let direction = bone.tail - bone.head;
    let length = direction.length();
    if length <= 1e-6 {
        return None;
    }
    let offset = (head - bone.head).length();
    bone.head = head;
    bone.tail = head + direction / length * length;
    bone.axes = build_axes(AxisRule::UpProjection, direction);
    Some(offset)
}

fn bone_head(name: BoneName, map: &HashMap<&str, Vec3>, height: f32) -> Result<Vec3, String> {
    if let Some(id) = head_landmark_id(name) {
        return landmark(map, id);
    }
    match name {
        BoneName::Jaw => Ok(landmark(map, "head")? + Vec3::new(0.0, JAW_HEAD_Y * height, JAW_HEAD_Z * height)),
        BoneName::ClavicleL | BoneName::ClavicleR => {
            Ok(landmark(map, "chest")?.lerp(landmark(map, "neck")?, CLAVICLE_NECK_BLEND))
        }
        // 指骨由 `append_hand_bones` 建骨，不走 landmark 流程。
        BoneName::Thumb01L | BoneName::Thumb02L | BoneName::Thumb03L
        | BoneName::Index01L | BoneName::Index02L | BoneName::Index03L
        | BoneName::Middle01L | BoneName::Middle02L | BoneName::Middle03L
        | BoneName::Ring01L | BoneName::Ring02L | BoneName::Ring03L
        | BoneName::Pinky01L | BoneName::Pinky02L | BoneName::Pinky03L
        | BoneName::Thumb01R | BoneName::Thumb02R | BoneName::Thumb03R
        | BoneName::Index01R | BoneName::Index02R | BoneName::Index03R
        | BoneName::Middle01R | BoneName::Middle02R | BoneName::Middle03R
        | BoneName::Ring01R | BoneName::Ring02R | BoneName::Ring03R
        | BoneName::Pinky01R | BoneName::Pinky02R | BoneName::Pinky03R => {
            Err(format!("bone '{}' has no landmark head", name.as_str()))
        }
        other => Err(format!("unknown bone '{}'", other.as_str())),
    }
}

fn bone_tail(name: BoneName, map: &HashMap<&str, Vec3>, height: f32) -> Result<Vec3, String> {
    Ok(match name {
        BoneName::Root => landmark(map, "root")? + Vec3::new(0.0, ROOT_TAIL_BACK * height, 0.0),
        BoneName::Pelvis => landmark(map, "spine_01")?,
        BoneName::Spine01 => landmark(map, "spine_02")?,
        BoneName::Spine02 => landmark(map, "chest")?,
        BoneName::Chest => landmark(map, "neck")?,
        BoneName::Neck => landmark(map, "head")?,
        BoneName::Head => {
            let head = landmark(map, "head")?;
            let neck = landmark(map, "neck")?;
            head + (head - neck).normalize_or_zero() * (HEAD_TAIL_LENGTH * height)
        }
        BoneName::Jaw => landmark(map, "jaw")?,
        // 面部骨的头尾来自网格推导，不来自 landmark 候选。
        BoneName::LidUpperL
        | BoneName::LidUpperR
        | BoneName::BrowL
        | BoneName::BrowR => return Err(format!("bone '{}' has no landmark tail", name.as_str())),
        BoneName::EyeL => landmark(map, "eye_l")? + Vec3::new(0.0, -EYE_TAIL_FORWARD * height, 0.0),
        BoneName::EyeR => landmark(map, "eye_r")? + Vec3::new(0.0, -EYE_TAIL_FORWARD * height, 0.0),
        BoneName::ClavicleL => landmark(map, "shoulder_l")?,
        BoneName::ClavicleR => landmark(map, "shoulder_r")?,
        BoneName::UpperArmL => landmark(map, "elbow_l")?,
        BoneName::UpperArmR => landmark(map, "elbow_r")?,
        BoneName::ForearmL => landmark(map, "wrist_l")?,
        BoneName::ForearmR => landmark(map, "wrist_r")?,
        BoneName::HandL => landmark(map, "hand_tip_l")?,
        BoneName::HandR => landmark(map, "hand_tip_r")?,
        BoneName::ThighL => landmark(map, "knee_l")?,
        BoneName::ThighR => landmark(map, "knee_r")?,
        BoneName::ShinL => landmark(map, "ankle_l")?,
        BoneName::ShinR => landmark(map, "ankle_r")?,
        BoneName::FootL => landmark(map, "toe_l")?,
        BoneName::FootR => landmark(map, "toe_r")?,
        BoneName::ToeL => {
            let toe = landmark(map, "toe_l")?;
            let ankle = landmark(map, "ankle_l")?;
            toe + (toe - ankle) * TOE_TAIL_RATIO
        }
        BoneName::ToeR => {
            let toe = landmark(map, "toe_r")?;
            let ankle = landmark(map, "ankle_r")?;
            toe + (toe - ankle) * TOE_TAIL_RATIO
        }
        // 指骨由 `append_hand_bones` 建骨，不走 landmark 流程。
        BoneName::Thumb01L | BoneName::Thumb02L | BoneName::Thumb03L
        | BoneName::Index01L | BoneName::Index02L | BoneName::Index03L
        | BoneName::Middle01L | BoneName::Middle02L | BoneName::Middle03L
        | BoneName::Ring01L | BoneName::Ring02L | BoneName::Ring03L
        | BoneName::Pinky01L | BoneName::Pinky02L | BoneName::Pinky03L
        | BoneName::Thumb01R | BoneName::Thumb02R | BoneName::Thumb03R
        | BoneName::Index01R | BoneName::Index02R | BoneName::Index03R
        | BoneName::Middle01R | BoneName::Middle02R | BoneName::Middle03R
        | BoneName::Ring01R | BoneName::Ring02R | BoneName::Ring03R
        | BoneName::Pinky01R | BoneName::Pinky02R | BoneName::Pinky03R => {
            return Err(format!("bone '{}' has no landmark tail", name.as_str()));
        }
    })
}

/// Build the frozen local basis for a bone direction (head→tail).
fn build_axes(rule: AxisRule, direction: Vec3) -> Mat3 {
    match rule {
        AxisRule::Character => Mat3::IDENTITY,
        // `PalmHinge` 的掌心法线不在这个入口的入参里，退化时按上投影处理；
        // 正常路径走 `build_finger_axes`。
        AxisRule::HingeFront | AxisRule::UpProjection | AxisRule::PalmHinge => {
            let y = direction.normalize();
            let primary = if rule == AxisRule::HingeFront { -Vec3::Y } else { Vec3::Z };
            let fallback = if rule == AxisRule::HingeFront { Vec3::Z } else { -Vec3::Y };
            let mut z = reject(primary, y);
            // SHA V1.0 §6: fall back to the secondary projection when the
            // bone is approximately parallel to the primary axis.
            if z.length() < PARALLEL_SNAP {
                z = reject(fallback, y);
            }
            let z = z.normalize_or_zero();
            // +X = +Y × +Z, giving an orthonormal right-handed frame.
            let x = y.cross(z);
            Mat3::from_cols(x, y, z)
        }
    }
}

/// Component of `vector` perpendicular to the unit vector `axis`.
fn reject(vector: Vec3, axis: Vec3) -> Vec3 {
    vector - axis * vector.dot(axis)
}
