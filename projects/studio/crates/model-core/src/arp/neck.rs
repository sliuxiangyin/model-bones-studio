//! ARP set_neck（auto_rig.py 29339-29649）与 align_neck_master（29334）的
//! 参考骨/变形骨部分 1:1 移植（阶段 2.4）。
//!
//! _set_skeleton 固定以 twist=True、bendy_segments=1 调用。直接调用 set_neck
//! 可切换 c_subneck 与 subneck_twist 的变形职责。只处理编辑骨，不创建姿态约束。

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
    if neck_count == 0 || neck_count >= 17 {
        return Err(SkeletonError::Unsupported(
            "set_neck neck_count out of range",
        ));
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
        if let Some(control) = rig.index_of("c_neck.x") {
            rig.set_connect(control, false);
            rig.set_head(control, head);
            rig.set_tail(control, rig.bone(neck_ref_i).tail);
        }
        rig.remove_bone("c_neck_master.x");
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
        None => (
            neck_ref.tail - neck_ref.head,
            neck_ref.head,
            neck_ref.parent,
        ),
        Some(first) => {
            let h = rig.bone(first).head;
            (neck_ref.tail - h, h, rig.bone(first).parent)
        }
    };
    let neck_roll = rig.bone(neck_ref_i).roll;
    let count_f = neck_count as f32;
    let control = require(rig, "c_neck.x")?;
    let master_parent = rig
        .bone(rig.index_of("c_subneck_1.x").unwrap_or(control))
        .parent;
    let same_count = rig
        .index_of(&format!("subneck_{}_ref.x", neck_count - 1))
        .is_some()
        && rig
            .index_of(&format!("subneck_{neck_count}_ref.x"))
            .is_none();
    let mut previous = None;
    for i in 1..neck_count {
        let ref_name = format!("subneck_{i}_ref.x");
        let reset = !same_count || rig.index_of(&ref_name).is_none();
        let ref_idx = create_or_get(rig, &ref_name, false, true);
        if reset {
            let head = neck_origin + (neck_vec * (i - 1) as f32) / count_f;
            rig.set_head(ref_idx, head);
            rig.set_tail(ref_idx, head + neck_vec / count_f);
            rig.set_roll(ref_idx, neck_roll);
        }
        let parent = if i == 1 {
            neck_parent_ref
        } else {
            rig.index_of(&format!("subneck_{}_ref.x", i - 1))
        };
        rig.set_parent(ref_idx, parent);
        if i != 1 {
            rig.set_connect(ref_idx, true);
        }
        let sub = create_or_get(rig, &format!("c_subneck_{i}.x"), !twist, false);
        rig.set_parent(sub, previous);
        rig.copy_transforms(ref_idx, sub);
        rig.set_deform(sub, !twist);
        previous = Some(sub);
        if twist {
            let tw_name = format!("subneck_twist_{i}.x");
            let tw_idx = create_or_get(rig, &tw_name, true, false);
            rig.copy_transforms(ref_idx, tw_idx);
            rig.set_parent(tw_idx, Some(sub));
        }
    }
    let master = create_or_get(rig, "c_neck_master.x", false, false);
    rig.set_head(master, neck_origin + neck_vec * 0.5);
    rig.set_tail(master, rig.bone(master).head + neck_vec * 0.5);
    rig.set_roll(master, neck_roll);
    rig.set_parent(master, master_parent);
    rig.set_parent(control, previous);
    rig.set_connect(control, true);
    let last_ref = require(rig, &format!("subneck_{}_ref.x", neck_count - 1))?;
    rig.set_parent(neck_ref_i, Some(last_ref));
    rig.set_connect(neck_ref_i, true);
    Ok(())
}

fn cleanup_stale(rig: &mut EditRig, neck_count: usize, twist: bool) {
    for i in neck_count..17 {
        rig.remove_bone(&format!("subneck_{i}_ref.x"));
        rig.remove_bone(&format!("c_subneck_{i}.x"));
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
