//! Frozen bone specs, axis rules and finger-bone tables.

/// root tail offset toward the character back, as a fraction of height `H`.
pub(super) const ROOT_TAIL_BACK: f32 = 0.041;
/// head-bone length beyond the head landmark, as a fraction of `H`.
pub(super) const HEAD_TAIL_LENGTH: f32 = 0.128;
/// eye control-bone tail offset toward the character front, fraction of `H`.
pub(super) const EYE_TAIL_FORWARD: f32 = 0.0101;
/// toe tail extension relative to the ankle→toe segment length.
pub(super) const TOE_TAIL_RATIO: f32 = 0.374;
/// clavicle head blend between the chest and neck landmarks (0 = chest).
pub(super) const CLAVICLE_NECK_BLEND: f32 = 0.775;
/// 下颌枢轴（髁突轴）到头 landmark 的偏移，H 归一化。
///
/// 数值来自实测：真实髁突 = 耳廓质心中点，位于 (±0.36, +0.014, 5.91)，
/// 而旧的草稿枢轴在 (0.011, −0.306, 5.801)——**前移 0.32、下沉 0.11**。
/// 绕错的枢轴转头，下颌会横向甩动而不是张开嘴，所以这里必须用实测值。
pub(super) const JAW_HEAD_Y: f32 = 0.0143;
pub(super) const JAW_HEAD_Z: f32 = 0.0495;

/// Frozen local-axis rules from SHA Skeleton 1.0 §6.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum AxisRule {
    /// `root`: local axes equal the character axes.
    Character,
    /// Hinge bones (`upper_arm`/`forearm`/`thigh`/`shin`): local `+Z` from
    /// the character-front projection, up as fallback.
    HingeFront,
    /// Every other bone: local `+Z` from the character-up projection,
    /// character front as fallback.
    UpProjection,
    /// 指骨（SHA 1.2）：局部 `+X` = **背侧**法线 × 指骨方向，也就是指节铰链轴；
    /// 局部 `+Z = +X × +Y` 指向掌心，所以正角度就是屈曲。
    /// 背侧法线来自这只手的 21 点（腕点/食指根/小指根定平面，拇指在哪一侧定
    /// 掌心），不能用世界 Z 投影——手掌一翻，投影出来的铰链轴就转到侧面去了。
    /// 拿不到法线时退回上投影。
    PalmHinge,
}

/// 指骨拓扑：每根骨的近端/远端点索引（MediaPipe 21 点）。顺序与
/// `FINGER_BONES_LEFT`/`FINGER_BONES_RIGHT` 一一对应。
pub(super) const FINGER_CHAIN: [(usize, usize); 15] = [
    // 拇指：掌骨段 + 近节 + 远节
    (1, 2),
    (2, 3),
    (3, 4),
    // 食指 / 中指 / 无名指 / 小指：近节 + 中节 + 远节
    (5, 6),
    (6, 7),
    (7, 8),
    (9, 10),
    (10, 11),
    (11, 12),
    (13, 14),
    (14, 15),
    (15, 16),
    (17, 18),
    (18, 19),
    (19, 20),
];

pub(super) const FINGER_BONES_LEFT: [BoneName; 15] = [
    BoneName::Thumb01L,
    BoneName::Thumb02L,
    BoneName::Thumb03L,
    BoneName::Index01L,
    BoneName::Index02L,
    BoneName::Index03L,
    BoneName::Middle01L,
    BoneName::Middle02L,
    BoneName::Middle03L,
    BoneName::Ring01L,
    BoneName::Ring02L,
    BoneName::Ring03L,
    BoneName::Pinky01L,
    BoneName::Pinky02L,
    BoneName::Pinky03L,
];

pub(super) const FINGER_BONES_RIGHT: [BoneName; 15] = [
    BoneName::Thumb01R,
    BoneName::Thumb02R,
    BoneName::Thumb03R,
    BoneName::Index01R,
    BoneName::Index02R,
    BoneName::Index03R,
    BoneName::Middle01R,
    BoneName::Middle02R,
    BoneName::Middle03R,
    BoneName::Ring01R,
    BoneName::Ring02R,
    BoneName::Ring03R,
    BoneName::Pinky01R,
    BoneName::Pinky02R,
    BoneName::Pinky03R,
];

/// 两只手的指骨表：(骨名, 近端点索引, 远端点索引)。`hand_bones` 用它出报告，
/// `append_hand_bones` 用它建骨，两边永远同一份拓扑。
pub fn finger_bone_segments() -> Vec<(&'static str, usize, usize)> {
    let mut out = Vec::with_capacity(30);
    for bones in [&FINGER_BONES_LEFT, &FINGER_BONES_RIGHT] {
        for (bone, (head, tail)) in bones.iter().zip(FINGER_CHAIN.iter()) {
            out.push((bone.as_str(), *head, *tail));
        }
    }
    out
}

pub(super) struct BoneSpec {
    pub(super) name: BoneName,
    pub(super) parent: Option<BoneName>,
    pub(super) rule: AxisRule,
}

fn spec(name: BoneName, rule: AxisRule) -> BoneSpec {
    BoneSpec { name, parent: name.parent(), rule }
}

/// The frozen bone list: base 26 plus SHA 1.2 finger bones.
/// Names, parents and deform flags all come from `BoneName`.
pub(super) fn bone_specs() -> Vec<BoneSpec> {
    let up = AxisRule::UpProjection;
    let hinge = AxisRule::HingeFront;
    let palm = AxisRule::PalmHinge;
    let mut out = vec![
        spec(BoneName::Root, AxisRule::Character),
        spec(BoneName::Pelvis, up),
        spec(BoneName::Spine01, up),
        spec(BoneName::Spine02, up),
        spec(BoneName::Chest, up),
        spec(BoneName::Neck, up),
        spec(BoneName::Head, up),
        spec(BoneName::Jaw, up),
        spec(BoneName::EyeL, up),
        spec(BoneName::EyeR, up),
        spec(BoneName::LidUpperL, up),
        spec(BoneName::LidUpperR, up),
        spec(BoneName::BrowL, up),
        spec(BoneName::BrowR, up),
        spec(BoneName::ClavicleL, up),
        spec(BoneName::ClavicleR, up),
        spec(BoneName::UpperArmL, hinge),
        spec(BoneName::UpperArmR, hinge),
        spec(BoneName::ForearmL, hinge),
        spec(BoneName::ForearmR, hinge),
        spec(BoneName::HandL, up),
        spec(BoneName::HandR, up),
        spec(BoneName::ThighL, hinge),
        spec(BoneName::ThighR, hinge),
        spec(BoneName::ShinL, hinge),
        spec(BoneName::ShinR, hinge),
        spec(BoneName::FootL, up),
        spec(BoneName::FootR, up),
        spec(BoneName::ToeL, up),
        spec(BoneName::ToeR, up),
    ];
    for name in BoneName::ALL {
        if name.is_finger() {
            out.push(spec(name, palm));
        }
    }
    out
}

/// Landmark id that provides the bone head when it is a plain landmark.
/// `jaw`, clavicles, facial and finger bones are derived elsewhere.
pub(super) fn head_landmark_id(name: BoneName) -> Option<&'static str> {
    if name.is_finger() {
        return None;
    }
    Some(match name {
        BoneName::Root => "root",
        BoneName::Pelvis => "pelvis",
        BoneName::Spine01 => "spine_01",
        BoneName::Spine02 => "spine_02",
        BoneName::Chest => "chest",
        BoneName::Neck => "neck",
        BoneName::Head => "head",
        BoneName::EyeL => "eye_l",
        BoneName::EyeR => "eye_r",
        BoneName::UpperArmL => "shoulder_l",
        BoneName::UpperArmR => "shoulder_r",
        BoneName::ForearmL => "elbow_l",
        BoneName::ForearmR => "elbow_r",
        BoneName::HandL => "wrist_l",
        BoneName::HandR => "wrist_r",
        BoneName::ThighL => "hip_l",
        BoneName::ThighR => "hip_r",
        BoneName::ShinL => "knee_l",
        BoneName::ShinR => "knee_r",
        BoneName::FootL => "ankle_l",
        BoneName::FootR => "ankle_r",
        BoneName::ToeL => "toe_l",
        BoneName::ToeR => "toe_r",
        BoneName::Jaw | BoneName::ClavicleL | BoneName::ClavicleR => return None,
        BoneName::LidUpperL
        | BoneName::LidUpperR
        | BoneName::BrowL
        | BoneName::BrowR => return None,
        _ => return None,
    })
}

/// Every landmark id the draft generator consumes.
pub(super) const REQUIRED_LANDMARKS: [&str; 26] = [
    "root", "pelvis", "spine_01", "spine_02", "chest", "neck", "head",
    "shoulder_l", "shoulder_r", "elbow_l", "elbow_r", "wrist_l", "wrist_r",
    "hand_tip_l", "hand_tip_r", "hip_l", "hip_r", "knee_l", "knee_r",
    "ankle_l", "ankle_r", "toe_l", "toe_r", "jaw", "eye_l", "eye_r",
];

pub(super) fn mirror_name(name: &str) -> String {
    if let Some(base) = name.strip_suffix("_l") {
        format!("{base}_r")
    } else if let Some(base) = name.strip_suffix("_r") {
        format!("{base}_l")
    } else {
        name.to_string()
    }
}

// "Approximately parallel" snap threshold from SHA V1.0 §6, sin(10°).
// Within this tilt of the primary axis the projected perpendicular side is
// decided by landmark noise rather than anatomy, which flips local Z
// between near-identical bones; the fallback projection is deterministic.
// sin(10 degrees), shared with the other cross-module thresholds in `config`.
// Bone names/hierarchy come from the frozen `BoneName` contract there too.
use crate::config::BoneName;

