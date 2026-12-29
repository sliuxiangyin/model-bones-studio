//! 阶段 1.7 的 MediaPipe / 侧车适配：Pose 33 点与双手 21 点回投影、下巴锚点。
//!
//! 纯转换 `input_from_detection` 不依赖 GPU，可直接用合成帧测试；`load_hands`
//! 与 `load_chin` 负责模型旁侧车与手部特写检测。

use std::path::Path;

use glam::Vec3;

use model_core::arp::match_ref::Side;
use model_core::arp::pose_markers::{pose, PoseInput};

use super::backproject::backproject_sha;
use super::candidates::MIN_VISIBILITY;
use super::detect::{LandmarkPoint, PoseDetection};
use super::mapping;
use crate::face_shot::FaceFrame;
use crate::loader::LoadedCharacter;

/// Pose 33 点 + 双手 21 点 → `PoseInput`（全部为 SHA 空间坐标）。
///
/// 每个 Pose 点用全身离屏图的深度缓冲回投影；落在背景上的点省略（不猜）。
/// 可见度低于 `MIN_VISIBILITY` 的点仍保留，但名字记入 `weak` 供提示。
/// 双手 21 点由手部侧车/特写检测给出（已是 SHA 空间），下巴锚点来自 FaceIt。
pub(super) fn input_from_detection(
    frame: &FaceFrame,
    detection: &PoseDetection,
    hands: [Option<[Vec3; 21]>; 2],
    chin: Option<Vec3>,
) -> (PoseInput, Vec<String>) {
    let mut input = PoseInput::new();
    let mut weak = Vec::new();
    for index in 0..pose::COUNT {
        let Some(landmark) = detection.landmarks.get(index) else {
            continue;
        };
        let Some(point) = backproject_sha(frame, landmark) else {
            continue;
        };
        input.set_pose(index, point);
        if low_visibility(landmark) {
            weak.push(mapping::landmark_name(index).to_string());
        }
    }
    for (side, points) in [(Side::Left, hands[0]), (Side::Right, hands[1])] {
        if let Some(points) = points {
            input.set_hand(side, points);
        }
    }
    input.chin = chin;
    (input, weak)
}

fn low_visibility(landmark: &LandmarkPoint) -> bool {
    landmark.visibility.unwrap_or(0.0) < MIN_VISIBILITY
}

/// 读取手部 21 点：优先手部侧车（与 `--bake-hands` 同源），缺失侧按需跑手部特写检测。
///
/// 侧车与特写检测返回的都是未做指骨中心校正的 SHA 回投影点；加载器内存里的
/// `loaded.hands` 被 `hand_fit::center_joints` 挪到了骨截面中心，这里不使用它，
/// 保证两条来源语义一致。
pub(super) fn load_hands(
    model_path: &Path,
    loaded: &LoadedCharacter,
    frame: &FaceFrame,
    detection: &PoseDetection,
    detect_missing: bool,
    progress: &mut impl FnMut(&str),
) -> ([Option<[Vec3; 21]>; 2], Vec<String>) {
    let signature = crate::hand_bones::vertex_signature(&loaded.body_mesh.positions);
    let (set, note) = crate::hand_bones::load_sidecar(model_path, signature);
    let mut hands: [Option<[Vec3; 21]>; 2] = [None, None];
    let mut notes = Vec::new();
    if let Some(set) = &set {
        if let Some(hand) = &set.left {
            hands[0] = Some(hand.points);
        }
        if let Some(hand) = &set.right {
            hands[1] = Some(hand.points);
        }
        notes.push(format!("侧车 {} 手", set.side_count()));
    } else if !note.is_empty() {
        notes.push(note);
    }
    if detect_missing && (hands[0].is_none() || hands[1].is_none()) {
        progress("手部特写与 21 点回投影");
        let request = [hands[0].is_none(), hands[1].is_none()];
        let anchors = crate::hand::bake::placements(frame, detection);
        let results = crate::hand::capture::automatic(model_path, request, Some(anchors));
        for (index, result) in results.into_iter().enumerate() {
            if !request[index] {
                continue;
            }
            let side = ["左手", "右手"][index];
            match result {
                Ok(points) => {
                    hands[index] = Some(points);
                    notes.push(format!("{side}特写检测成功"));
                }
                Err(error) => notes.push(format!("{side}特写检测失败：{error:#}")),
            }
        }
    }
    (hands, notes)
}

/// 读取 FaceIt 侧车保存的下巴锚点（`chin_center` 优先，缺省回退 `chin_bottom`）。
///
/// 2026-12-29 实机标定：三份真实样本上 ARP 3.78.46 自带 AI 的 `chin` 关键点 z
/// 始终比 FaceIt `chin_bottom`（MP 152，下巴最低点）高约 0.006–0.040，而
/// `chin_center`（`blend(mp:152, mp:17)@0.28`）残差更小（0.004–0.019）；
/// 因此取更接近原版 `chin_loc` 语义的 `chin_center`，缺少时再回退 `chin_bottom`。
pub(super) fn load_chin(model_path: &Path) -> Option<Vec3> {
    let set = crate::faceit_landmarks::load_document(model_path).ok().flatten()?;
    let position = |name: &str| {
        set.landmarks
            .iter()
            .find(|landmark| landmark.name == name)
            .and_then(|landmark| landmark.position)
    };
    position("chin_center").or_else(|| position("chin_bottom"))
}
