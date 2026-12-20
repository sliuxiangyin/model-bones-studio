//! MediaPipe Pose landmark 索引表。
//!
//! 索引定义来自 MediaPipe 官方 Pose Landmarker（33 点）。命名里的 `left`/
//! `right` 是**被摄者**的左右，与 SHA 的角色左右（+X 左 / -X 右）是否一致，
//! 必须实机用基准角色校验一次再写死——不能靠推理。详见
//! `蓝图/MediaPipe人体检测与骨架生成需求设计.md` §4.3。

/// 33 个 landmark 的语义名，顺序即官方索引。
pub const POSE_LANDMARK_NAMES: [&str; 33] = [
    "nose",
    "eye_inner_l",
    "eye_l",
    "eye_outer_l",
    "eye_inner_r",
    "eye_r",
    "eye_outer_r",
    "ear_l",
    "ear_r",
    "mouth_l",
    "mouth_r",
    "shoulder_l",
    "shoulder_r",
    "elbow_l",
    "elbow_r",
    "wrist_l",
    "wrist_r",
    "pinky_l",
    "pinky_r",
    "index_l",
    "index_r",
    "thumb_l",
    "thumb_r",
    "hip_l",
    "hip_r",
    "knee_l",
    "knee_r",
    "ankle_l",
    "ankle_r",
    "heel_l",
    "heel_r",
    "foot_index_l",
    "foot_index_r",
];

/// 官方索引常量，避免在代码里散落魔法数字。
pub mod index {
    pub const NOSE: usize = 0;
    pub const EAR_L: usize = 7;
    pub const EAR_R: usize = 8;
    pub const MOUTH_L: usize = 9;
    pub const MOUTH_R: usize = 10;
    pub const SHOULDER_L: usize = 11;
    pub const SHOULDER_R: usize = 12;
    pub const ELBOW_L: usize = 13;
    pub const ELBOW_R: usize = 14;
    pub const WRIST_L: usize = 15;
    pub const WRIST_R: usize = 16;
    pub const PINKY_L: usize = 17;
    pub const PINKY_R: usize = 18;
    pub const INDEX_L: usize = 19;
    pub const INDEX_R: usize = 20;
    pub const THUMB_L: usize = 21;
    pub const THUMB_R: usize = 22;
    pub const HIP_L: usize = 23;
    pub const HIP_R: usize = 24;
    pub const KNEE_L: usize = 25;
    pub const KNEE_R: usize = 26;
    pub const ANKLE_L: usize = 27;
    pub const ANKLE_R: usize = 28;
    pub const HEEL_L: usize = 29;
    pub const HEEL_R: usize = 30;
    pub const FOOT_INDEX_L: usize = 31;
    pub const FOOT_INDEX_R: usize = 32;
}

/// landmark 索引的语义名。
pub fn landmark_name(index: usize) -> &'static str {
    POSE_LANDMARK_NAMES.get(index).copied().unwrap_or("unknown")
}

/// MediaPipe 索引 → SHA 地标 id 的直连表。
///
/// 只包含"检测点本身就是这个关节"的项；`hand_tip` 由食指与小鱼指合成，
/// 中轴点由插值得到，都不在表里。MediaPipe 的 heel 点没有对应的 SHA 骨，
/// 不用（脚跟只用于踝与脚尖的合理性判断）。
///
/// **左右方向待实机校验**：这里按"MediaPipe 的 `left_*` = 被摄者左 = SHA +X"
/// 写。MediaPipe 的 Face canonical mesh 存在已知的 X 镜像（`face::annotate`
/// 已实测并对调），两个检测器的左右语义不保证一致，必须拿基准角色实跑一次。
pub const DIRECT_SHA_MAP: [(usize, &str); 14] = [
    (index::SHOULDER_L, "shoulder_l"),
    (index::SHOULDER_R, "shoulder_r"),
    (index::ELBOW_L, "elbow_l"),
    (index::ELBOW_R, "elbow_r"),
    (index::WRIST_L, "wrist_l"),
    (index::WRIST_R, "wrist_r"),
    (index::HIP_L, "hip_l"),
    (index::HIP_R, "hip_r"),
    (index::KNEE_L, "knee_l"),
    (index::KNEE_R, "knee_r"),
    (index::ANKLE_L, "ankle_l"),
    (index::ANKLE_R, "ankle_r"),
    (index::FOOT_INDEX_L, "toe_l"),
    (index::FOOT_INDEX_R, "toe_r"),
];
