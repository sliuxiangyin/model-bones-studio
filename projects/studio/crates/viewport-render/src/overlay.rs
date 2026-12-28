//! Overlay design data shared with the GPU overlay pass.
//!
//! The old CPU rasteriser forced a depth readback every frame. Skeleton
//! segments, landmark dots and the selected-component outline are now drawn
//! by `post.wgsl`; this module keeps the frozen colour/anchor decisions so the
//! GPU pass and any future exporter agree on what an overlay means.

use crate::config::BoneName;
use crate::skeleton::SkeletonBone;

pub(crate) fn bone_overlay_colors(bone: &SkeletonBone, selected: bool) -> ([u8; 4], [u8; 4]) {
    if selected {
        // Selected bone: bright white-yellow regardless of side.
        ([255, 255, 235, 255], [140, 140, 120, 255])
    } else if !bone.deform {
        ([190, 195, 205, 255], [105, 110, 120, 255])
    } else if bone.name.ends_with("_l") {
        ([90, 200, 255, 255], [45, 100, 130, 255])
    } else if bone.name.ends_with("_r") {
        ([255, 115, 155, 255], [130, 58, 78, 255])
    } else {
        ([255, 200, 70, 255], [128, 100, 35, 255])
    }
}

pub(crate) fn landmark_overlay_color(id: &str) -> [u8; 4] {
    if id.ends_with("_l") {
        [65, 205, 255, 255]
    } else if id.ends_with("_r") {
        [255, 105, 155, 255]
    } else {
        [255, 190, 55, 255]
    }
}

/// Dimmed ring shown when a landmark or bone head sits behind the mesh.
pub(crate) fn occluded_color(color: [u8; 4]) -> [u8; 4] {
    [color[0] / 2, color[1] / 2, color[2] / 2, 255]
}

pub(crate) fn landmark_anchor_bone(id: &str) -> &str {
    match id {
        "eye_l" | "eye_r" => BoneName::Head.as_str(),
        "hand_tip_l" => BoneName::HandL.as_str(),
        "hand_tip_r" => BoneName::HandR.as_str(),
        "shoulder_l" => BoneName::UpperArmL.as_str(),
        "shoulder_r" => BoneName::UpperArmR.as_str(),
        "elbow_l" => BoneName::ForearmL.as_str(),
        "elbow_r" => BoneName::ForearmR.as_str(),
        "wrist_l" => BoneName::HandL.as_str(),
        "wrist_r" => BoneName::HandR.as_str(),
        "hip_l" => BoneName::ThighL.as_str(),
        "hip_r" => BoneName::ThighR.as_str(),
        "knee_l" => BoneName::ShinL.as_str(),
        "knee_r" => BoneName::ShinR.as_str(),
        "ankle_l" => BoneName::FootL.as_str(),
        "ankle_r" => BoneName::FootR.as_str(),
        other => other,
    }
}
