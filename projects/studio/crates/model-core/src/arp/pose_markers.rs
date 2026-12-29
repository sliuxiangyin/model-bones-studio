//! MediaPipe 关键点 → ARP 身体手动标记（`*_loc`）与手指 `*_auto` 标记。
//!
//! ARP 原版由用户拖动手动标记、或由 ARP 自带 AI 图像检测（`_set_markers_from_keypoints` /
//! `_set_markers_fingers_from_keypoints`）写入 `*_loc`；Studio 用现有 MediaPipe 自动检测
//! （Pose 33 点 + Hand 21 点，均为 SHA 世界空间回投影结果）替代这两步输入。
//! 标记名与 ARP 原版一致：左侧用无后缀名，右侧用 `_sym`（`Side::marker_suffix`）。
//!
//! 关节语义对照（每一行都是 MediaPipe 官方关节点 ↔ ARP 标记定义，不做比例外推）：
//!
//! | ARP 标记 | MediaPipe Pose / Hand |
//! |---|---|
//! | `shoulder_loc` | Pose `shoulder`（肩关节） |
//! | `elbow_loc` | Pose `elbow` |
//! | `hand_loc` | Pose `wrist` |
//! | `foot_loc` | Pose `ankle`（ARP 里脚标记就放在踝高） |
//! | `thigh_loc` | Pose `hip`（髋关节） |
//! | `knee_loc` | Pose `knee` |
//! | `hand_tip_loc` | 食指与小鱼指中点（Studio 既有 `hand_tip` 语义） |
//! | `root_loc` | 左右 `hip` 中点 |
//! | `neck_loc` | 肩中点 → FaceIt 下巴锚点 30%（2026-12-29 实机标定，见 `NECK_SHOULDER_TO_CHIN`） |
//! | `chin_loc` | FaceIt 下巴锚点（`chin_center` 优先，缺省回退 `chin_bottom`；MediaPipe Pose 没有下巴点） |
//! | `head_tip_loc` | 可缺省：ARP `_auto_detect` 自己会用射线/包围盒回退 |
//!
//! 手指标记沿用 ARP **LEGACY** 引擎的 `*_auto` 名（`_match_ref` 读取的那一套），
//! 取 MediaPipe Hand 21 点的同名关节：`{f}_bot`=MCP、`{f}_phal_2`=PIP、`{f}_phal_1`=DIP、
//! `{f}_top`=TIP（拇指：`_bot`=`_phal_2`=MCP、`_phal_1`=IP）；掌骨根 `{f}_root` 与
//! `middle_bot` 用 ARP 原版公式：
//! - 非拇指 `{f}_root = wrist + (MCP - wrist) * 0.3`（`_auto_detect` 第 4383 行）
//! - 拇指 `thumb_root = (wrist + MCP) * 0.5`（第 4386 行）
//! - `middle_bot = 中指 MCP`（`_match_ref` 第 2682 行手掌朝向用）

use super::body_markers::BodyMarkers;
use super::match_ref::Side;
use glam::Vec3;

/// MediaPipe Pose 官方 33 点索引（与 `src/pose_detect/mapping.rs` 一致）。
pub mod pose {
    pub const NOSE: usize = 0;
    pub const EAR_L: usize = 7;
    pub const EAR_R: usize = 8;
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
    pub const HIP_L: usize = 23;
    pub const HIP_R: usize = 24;
    pub const KNEE_L: usize = 25;
    pub const KNEE_R: usize = 26;
    pub const ANKLE_L: usize = 27;
    pub const ANKLE_R: usize = 28;
    /// 33 个 landmark 的数量。
    pub const COUNT: usize = 33;
}

/// MediaPipe Hand 21 点索引。
pub mod hand {
    pub const WRIST: usize = 0;
    pub const THUMB_MCP: usize = 2;
    pub const THUMB_IP: usize = 3;
    pub const THUMB_TIP: usize = 4;
    /// 21 个 landmark 的数量。
    pub const COUNT: usize = 21;
}

/// ARP `neck_loc` 换算（2026-12-29 标定）：肩中点 → FaceIt 下巴锚点 30%。
///
/// 依据：在三份真实样本（nren-12_preview、role-1_export、role-1）上用 ARP 3.78.46
/// 自带 AI 关键点（`Guess Markers`）测得 neck 标记位于肩→下巴的 0.308 / 0.281 / 0.389
/// （中位 0.308）；旧肩耳 0.55 比例在 nren-12 上使 `neck_loc.z` 高过 `chin_loc.z`，
/// 让原版 `_auto_detect` 的 `head_height = chin.z + (chin.z - neck.z) * 0.2` 落到下巴以下。
/// 残差与样本数据见 STATUS.md 2026-12-29 条目。
pub const NECK_SHOULDER_TO_CHIN: f32 = 0.30;

/// 缺少 FaceIt 下巴锚点时的肩耳回退比例（延续 Studio 既有 `pose_detect/candidates.rs`
/// 的 0.55 语义）；`_auto_detect` BODY 分支仍会因缺 `chin_loc` 报错。
pub const NECK_SHOULDER_TO_HEAD: f32 = 0.55;

/// ARP `_auto_detect` 的掌骨根比例（腕 → MCP）。
const FINGER_ROOT_FACTOR: f32 = 0.3;

/// 每根手指在 21 点里的四个关节：MCP（拇指 CMC 之后的 MCP）、PIP（拇指 IP 之前的 MCP）、DIP/IP、TIP。
struct FingerJoints {
    name: &'static str,
    mcp: usize,
    pip: usize,
    dip: usize,
    tip: usize,
}

const FINGERS: [FingerJoints; 5] = [
    FingerJoints { name: "thumb", mcp: 2, pip: 2, dip: 3, tip: 4 },
    FingerJoints { name: "index", mcp: 5, pip: 6, dip: 7, tip: 8 },
    FingerJoints { name: "middle", mcp: 9, pip: 10, dip: 11, tip: 12 },
    FingerJoints { name: "ring", mcp: 13, pip: 14, dip: 15, tip: 16 },
    FingerJoints { name: "pinky", mcp: 17, pip: 18, dip: 19, tip: 20 },
];

/// MediaPipe 检测结果（全部为 SHA 世界空间位置）。
#[derive(Clone, Debug)]
pub struct PoseInput {
    /// 33 个 Pose 点；`None` 表示未检出或回投影失败。
    pub pose: [Option<Vec3>; pose::COUNT],
    /// 左右手 21 点，下标与 `Side::index()` 一致（0 左 / 1 右）。
    pub hands: [Option<[Vec3; hand::COUNT]>; 2],
    /// FaceIt 下巴锚点（ARP `chin_loc`）。
    pub chin: Option<Vec3>,
    /// ARP `head_tip_loc`；缺省时不写，交给 `_auto_detect` 的射线/包围盒回退。
    pub head_tip: Option<Vec3>,
}

impl Default for PoseInput {
    fn default() -> Self {
        Self::new()
    }
}

impl PoseInput {
    pub fn new() -> Self {
        Self { pose: [None; pose::COUNT], hands: [None; 2], chin: None, head_tip: None }
    }

    /// 写入一个 Pose 点。
    pub fn set_pose(&mut self, index: usize, point: Vec3) -> &mut Self {
        if index < pose::COUNT {
            self.pose[index] = Some(point);
        }
        self
    }

    /// 写入一侧手的 21 点。
    pub fn set_hand(&mut self, side: Side, points: [Vec3; hand::COUNT]) -> &mut Self {
        self.hands[side.index()] = Some(points);
        self
    }

    /// 读取一个 Pose 点。
    pub fn pose_point(&self, index: usize) -> Option<Vec3> {
        self.pose.get(index).copied().flatten()
    }
}

fn midpoint(a: Option<Vec3>, b: Option<Vec3>) -> Option<Vec3> {
    Some((a? + b?) * 0.5)
}

/// 肩中点 → 下巴锚点按 `NECK_SHOULDER_TO_CHIN` 取 x/z；深度 y 保留肩线。
/// 默认 `smart_depth=false` 时原版会用射线重取深度；`smart_depth=true` 直接采用该 y。
fn neck_from_shoulder_chin(shoulder_mid: Vec3, chin: Vec3) -> Vec3 {
    let mut point = shoulder_mid.lerp(chin, NECK_SHOULDER_TO_CHIN);
    point.y = shoulder_mid.y;
    point
}

/// MediaPipe 检测结果 → ARP 手动标记 + 手指 `*_auto` 标记。
pub fn pose_to_markers(input: &PoseInput) -> BodyMarkers {
    let mut markers = BodyMarkers::new();
    let p = |i: usize| input.pose_point(i);

    let shoulder_l = p(pose::SHOULDER_L);
    let shoulder_r = p(pose::SHOULDER_R);
    let hip_l = p(pose::HIP_L);
    let hip_r = p(pose::HIP_R);

    if let Some(root) = midpoint(hip_l, hip_r) {
        markers.insert("root_loc", root);
    }
    if let Some(shoulder_mid) = midpoint(shoulder_l, shoulder_r) {
        if let Some(chin) = input.chin {
            markers.insert("neck_loc", neck_from_shoulder_chin(shoulder_mid, chin));
        } else if let Some(ear_mid) = midpoint(p(pose::EAR_L), p(pose::EAR_R)) {
            markers.insert("neck_loc", shoulder_mid.lerp(ear_mid, NECK_SHOULDER_TO_HEAD));
        }
    }
    if let Some(chin) = input.chin {
        markers.insert("chin_loc", chin);
    }
    if let Some(head_tip) = input.head_tip {
        markers.insert("head_tip_loc", head_tip);
    }

    let left = [
        pose::SHOULDER_L,
        pose::ELBOW_L,
        pose::WRIST_L,
        pose::ANKLE_L,
        pose::HIP_L,
        pose::KNEE_L,
        pose::INDEX_L,
        pose::PINKY_L,
    ];
    let right = [
        pose::SHOULDER_R,
        pose::ELBOW_R,
        pose::WRIST_R,
        pose::ANKLE_R,
        pose::HIP_R,
        pose::KNEE_R,
        pose::INDEX_R,
        pose::PINKY_R,
    ];
    insert_side(&mut markers, input, Side::Left, &left);
    insert_side(&mut markers, input, Side::Right, &right);
    markers
}

fn insert_side(markers: &mut BodyMarkers, input: &PoseInput, side: Side, idx: &[usize; 8]) {
    let ms = side.marker_suffix();
    let p = |i: usize| input.pose_point(i);
    let named = [
        ("shoulder_loc", idx[0]),
        ("elbow_loc", idx[1]),
        ("hand_loc", idx[2]),
        ("foot_loc", idx[3]),
        ("thigh_loc", idx[4]),
        ("knee_loc", idx[5]),
    ];
    for (base, point_index) in named {
        if let Some(point) = p(point_index) {
            markers.insert(format!("{base}{ms}"), point);
        }
    }
    if let Some(tip) = midpoint(p(idx[6]), p(idx[7])) {
        markers.insert(format!("hand_tip_loc{ms}"), tip);
    }
    if let Some(points) = input.hands[side.index()] {
        insert_fingers(markers, side, p(idx[2]).unwrap_or(points[hand::WRIST]), &points);
    }
}

fn insert_fingers(
    markers: &mut BodyMarkers,
    side: Side,
    wrist: Vec3,
    points: &[Vec3; hand::COUNT],
) {
    let auto = |base: &str| format!("{base}{}_auto", side.suffix());
    for finger in &FINGERS {
        let mcp = points[finger.mcp];
        markers.insert(auto(&format!("{}_bot", finger.name)), mcp);
        markers.insert(auto(&format!("{}_phal_2", finger.name)), points[finger.pip]);
        markers.insert(auto(&format!("{}_phal_1", finger.name)), points[finger.dip]);
        markers.insert(auto(&format!("{}_top", finger.name)), points[finger.tip]);
        let root = if finger.name == "thumb" {
            (wrist + mcp) * 0.5
        } else {
            wrist + (mcp - wrist) * FINGER_ROOT_FACTOR
        };
        markers.insert(auto(&format!("{}_root", finger.name)), root);
        if finger.name == "middle" {
            markers.insert(auto("middle_bot"), mcp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn symmetric_pose() -> PoseInput {
        let mut input = PoseInput::new();
        input.set_pose(pose::SHOULDER_L, Vec3::new(0.18, 0.01, 1.42));
        input.set_pose(pose::SHOULDER_R, Vec3::new(-0.18, 0.01, 1.42));
        input.set_pose(pose::ELBOW_L, Vec3::new(0.42, 0.02, 1.25));
        input.set_pose(pose::ELBOW_R, Vec3::new(-0.42, 0.02, 1.25));
        input.set_pose(pose::WRIST_L, Vec3::new(0.65, 0.0, 1.08));
        input.set_pose(pose::WRIST_R, Vec3::new(-0.65, 0.0, 1.08));
        input.set_pose(pose::ANKLE_L, Vec3::new(0.10, 0.0, 0.08));
        input.set_pose(pose::ANKLE_R, Vec3::new(-0.10, 0.0, 0.08));
        input.set_pose(pose::HIP_L, Vec3::new(0.10, 0.0, 0.95));
        input.set_pose(pose::HIP_R, Vec3::new(-0.10, 0.0, 0.95));
        input.set_pose(pose::KNEE_L, Vec3::new(0.10, -0.02, 0.50));
        input.set_pose(pose::KNEE_R, Vec3::new(-0.10, -0.02, 0.50));
        input.set_pose(pose::EAR_L, Vec3::new(0.08, 0.0, 1.62));
        input.set_pose(pose::EAR_R, Vec3::new(-0.08, 0.0, 1.62));
        input.set_pose(pose::INDEX_L, Vec3::new(0.72, -0.03, 1.05));
        input.set_pose(pose::PINKY_L, Vec3::new(0.72, 0.03, 1.04));
        input.set_pose(pose::INDEX_R, Vec3::new(-0.72, -0.03, 1.05));
        input.set_pose(pose::PINKY_R, Vec3::new(-0.72, 0.03, 1.04));
        input.chin = Some(Vec3::new(0.0, -0.08, 1.55));
        input
    }

    #[test]
    fn pose_fills_body_markers_per_side() {
        let mut input = symmetric_pose();
        input.head_tip = Some(Vec3::new(0.0, 0.0, 1.80));
        let markers = pose_to_markers(&input);
        assert_eq!(markers.get("root_loc"), Some(Vec3::new(0.0, 0.0, 0.95)));
        assert_eq!(markers.get("shoulder_loc"), Some(Vec3::new(0.18, 0.01, 1.42)));
        assert_eq!(markers.get("shoulder_loc_sym"), Some(Vec3::new(-0.18, 0.01, 1.42)));
        assert_eq!(markers.get("elbow_loc"), Some(Vec3::new(0.42, 0.02, 1.25)));
        assert_eq!(markers.get("hand_loc_sym"), Some(Vec3::new(-0.65, 0.0, 1.08)));
        assert_eq!(markers.get("foot_loc"), Some(Vec3::new(0.10, 0.0, 0.08)));
        assert_eq!(markers.get("thigh_loc_sym"), Some(Vec3::new(-0.10, 0.0, 0.95)));
        assert_eq!(markers.get("knee_loc"), Some(Vec3::new(0.10, -0.02, 0.50)));
        assert_eq!(markers.get("chin_loc"), Some(Vec3::new(0.0, -0.08, 1.55)));
        assert_eq!(markers.get("head_tip_loc"), Some(Vec3::new(0.0, 0.0, 1.80)));
        // 颈点 = 肩中点 (0, 0.01, 1.42) → 下巴锚点 (0, -0.08, 1.55) 30%（y 保留肩线）
        let neck = markers.get("neck_loc").unwrap();
        let expected = Vec3::new(0.0, 0.01, 1.42 + (1.55 - 1.42) * 0.30);
        assert!((neck - expected).length() < 1e-6, "got {neck}, want {expected}");
        // 指尖 = 食指与小鱼指中点
        let tip = markers.get("hand_tip_loc").unwrap();
        assert!((tip - Vec3::new(0.72, 0.0, 1.045)).length() < 1e-6);
        assert!(markers.get("hand_tip_loc_sym").is_some());
    }

    #[test]
    fn fingers_map_to_legacy_auto_markers() {
        let mut input = symmetric_pose();
        let mut hand = [Vec3::ZERO; hand::COUNT];
        for (i, slot) in hand.iter_mut().enumerate() {
            *slot = Vec3::new(0.65 + i as f32 * 0.01, i as f32 * 0.001, 1.08 - i as f32 * 0.001);
        }
        hand[hand::WRIST] = Vec3::new(0.65, 0.0, 1.08);
        input.set_hand(Side::Left, hand);
        let markers = pose_to_markers(&input);
        let wrist = Vec3::new(0.65, 0.0, 1.08);
        assert_eq!(markers.get("index_bot.l_auto"), Some(hand[5]));
        assert_eq!(markers.get("index_phal_2.l_auto"), Some(hand[6]));
        assert_eq!(markers.get("index_phal_1.l_auto"), Some(hand[7]));
        assert_eq!(markers.get("index_top.l_auto"), Some(hand[8]));
        let expected_root = wrist + (hand[5] - wrist) * 0.3;
        assert!((markers.get("index_root.l_auto").unwrap() - expected_root).length() < 1e-6);
        assert_eq!(markers.get("thumb_bot.l_auto"), Some(hand[2]));
        assert_eq!(markers.get("thumb_phal_2.l_auto"), Some(hand[2]));
        assert_eq!(markers.get("thumb_phal_1.l_auto"), Some(hand[3]));
        assert_eq!(markers.get("thumb_top.l_auto"), Some(hand[4]));
        let expected_thumb_root = (wrist + hand[2]) * 0.5;
        assert!(
            (markers.get("thumb_root.l_auto").unwrap() - expected_thumb_root).length() < 1e-6
        );
        assert_eq!(markers.get("middle_bot.l_auto"), Some(hand[9]));
        // 右手没有手部检测时不下手指标记
        assert!(!markers.contains("index_bot.r_auto"));
    }

    #[test]
    fn missing_landmarks_are_omitted_not_guessed() {
        let mut input = PoseInput::new();
        input.set_pose(pose::HIP_L, Vec3::new(0.1, 0.0, 0.95));
        let markers = pose_to_markers(&input);
        assert_eq!(markers.get("thigh_loc"), Some(Vec3::new(0.1, 0.0, 0.95)));
        assert!(!markers.contains("root_loc"));
        assert!(!markers.contains("neck_loc"));
        assert!(!markers.contains("shoulder_loc"));
        assert!(!markers.contains("chin_loc"));
    }
}
