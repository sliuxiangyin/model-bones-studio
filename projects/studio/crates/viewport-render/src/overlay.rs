//! Overlay design data shared with the GPU overlay pass.
//!
//! The old CPU rasteriser forced a depth readback every frame. Octahedral
//! bones are drawn by `bone_octa.wgsl`, while landmark dots, controllers,
//! annotations and the selected-component outline are drawn by `post.wgsl`;
//! this module keeps the frozen colour/anchor decisions so the GPU passes and
//! any future exporter agree on what an overlay means.

use crate::skeleton::SkeletonBone;

pub(crate) fn bone_overlay_colors(bone: &SkeletonBone, selected: bool) -> ([u8; 4], [u8; 4]) {
    if selected {
        // Selected bone: bright white-yellow regardless of side.
        ([255, 255, 235, 255], [140, 140, 120, 255])
    } else if !bone.deform {
        ([190, 195, 205, 255], [105, 110, 120, 255])
    } else if bone.name.ends_with("_l") || bone.name.ends_with(".l") {
        ([90, 200, 255, 255], [45, 100, 130, 255])
    } else if bone.name.ends_with("_r") || bone.name.ends_with(".r") {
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
        "eye_l" | "eye_r" => "head.x",
        "hand_tip_l" => "hand.l",
        "hand_tip_r" => "hand.r",
        "shoulder_l" => "shoulder.l",
        "shoulder_r" => "shoulder.r",
        "elbow_l" => "forearm_stretch.l",
        "elbow_r" => "forearm_stretch.r",
        "wrist_l" => "hand.l",
        "wrist_r" => "hand.r",
        "hip_l" => "thigh_stretch.l",
        "hip_r" => "thigh_stretch.r",
        "knee_l" => "leg_stretch.l",
        "knee_r" => "leg_stretch.r",
        "ankle_l" => "foot.l",
        "ankle_r" => "foot.r",
        other => other,
    }
}
