//! Visible and occluded bone colours for the GPU octahedral overlay.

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
