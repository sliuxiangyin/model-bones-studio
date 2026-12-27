//! ARP set_neck（auto_rig.py 29339-29649）与 align_neck_master（29334）的
//! 参考骨/变形骨部分 1:1 移植（阶段 2.4）。
//!
//! _set_skeleton 固定以 twist=True、bendy_segments=1 调用；此处只产出参考骨
//! subneck_i_ref.x 与变形骨 subneck_twist_i.x（原版 edit_bones.new 默认
//! use_deform=True），并更新 neck_ref.x 的父级与连接吸附。控制器（c_subneck_*、
//! c_neck_master、*_twist_tar）与骨自定义属性（neck_count 等）不建模；原版依赖
//! neck_count 属性跳过同数量几何重置的分支按总是更新处理，建骨顺序与数值一致。

use super::edit_rig::EditRig;
use super::smart_skeleton::SkeletonError;

fn require(rig: &EditRig, name: &str) -> Result<usize, SkeletonError> {
    rig.index_of(name)
        .ok_or_else(|| SkeletonError::MissingBone(name.to_string()))
}

fn create_or_get(rig: &mut EditRig, name: &str, deform: bool, reference: bool) -> usize {
    match rig.index_of(name) {
        Some(i) => i,
        None => rig.create_bone(name, deform, reference),
    }
}

/// set_neck(neck_count, twist)：side 固定为 .x（对应 _set_skeleton 无选择骨骼调用）。
pub fn set_neck(rig: &mut EditRig, neck_count: usize, twist: bool) -> Result<(), SkeletonError> {
    let twist = twist && neck_count > 1;
    if neck_count > 1 && !twist {
        return Err(SkeletonError::Unsupported("set_neck 无扭曲多段分支"));
    }
    if neck_count == 0 || neck_count >= 17 {
        return Err(SkeletonError::Unsupported("set_neck neck_count out of range"));
    }
    let neck_ref_i = require(rig, "neck_ref.x")?;
    if neck_count > 1 {
        multi_neck(rig, neck_ref_i, neck_count, twist)?;
    } else if let Some(sub1) = rig.index_of("subneck_1_ref.x") {
        // 29470-29476：恢复单段颈部（清子骨前先接回原父级与 head）。
        let head = rig.bone(sub1).head;
        let parent = rig.bone(sub1).parent;
        rig.set_head(neck_ref_i, head);
        rig.set_parent(neck_ref_i, parent);
    }
    cleanup_stale(rig, neck_count, twist);
    Ok(())
}

fn multi_neck(
    rig: &mut EditRig,
    neck_ref_i: usize,
    neck_count: usize,
    twist: bool,
) -> Result<(), SkeletonError> {
    let first_subneck = rig.index_of("subneck_1_ref.x");
    let neck_ref = rig.bone(neck_ref_i);
    let (neck_vec, neck_origin, neck_parent_ref) = match first_subneck {
        None => (neck_ref.tail - neck_ref.head, neck_ref.head, neck_ref.parent),
        Some(first) => {
            let h = rig.bone(first).head;
            (neck_ref.tail - h, h, rig.bone(first).parent)
        }
    };
    let neck_roll = rig.bone(neck_ref_i).roll;
    let count_f = neck_count as f32;
    for i in 1..neck_count {
        let ref_name = format!("subneck_{i}_ref.x");
        let ref_idx = create_or_get(rig, &ref_name, false, true);
        let head = neck_origin + neck_vec * ((i - 1) as f32 / count_f);
        rig.set_head(ref_idx, head);
        rig.set_tail(ref_idx, head + neck_vec / count_f);
        rig.set_roll(ref_idx, neck_roll);
        let parent = if i == 1 {
            neck_parent_ref
        } else {
            rig.index_of(&format!("subneck_{}_ref.x", i - 1))
        };
        rig.set_parent(ref_idx, parent);
        if i != 1 {
            rig.set_connect(ref_idx, true);
        }
        if twist {
            let tw_name = format!("subneck_twist_{i}.x");
            let tw_idx = create_or_get(rig, &tw_name, true, false);
            rig.copy_transforms(ref_idx, tw_idx);
        }
    }
    let last_ref = require(rig, &format!("subneck_{}_ref.x", neck_count - 1))?;
    rig.set_parent(neck_ref_i, Some(last_ref));
    rig.set_connect(neck_ref_i, true);
    Ok(())
}

fn cleanup_stale(rig: &mut EditRig, neck_count: usize, twist: bool) {
    for i in neck_count..17 {
        rig.remove_bone(&format!("subneck_{i}_ref.x"));
        rig.remove_bone(&format!("subneck_twist_{i}.x"));
    }
    if !twist {
        for i in 0..17 {
            rig.remove_bone(&format!("subneck_twist_{i}.x"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_neck_is_noop_on_fresh_template() {
        let mut rig = EditRig::from_template();
        let before = rig.bone(rig.index_of("neck_ref.x").unwrap()).clone();
        set_neck(&mut rig, 1, true).unwrap();
        let after = rig.bone(rig.index_of("neck_ref.x").unwrap());
        assert_eq!(before.head, after.head);
        assert_eq!(before.tail, after.tail);
        assert_eq!(before.parent, after.parent);
    }
}
