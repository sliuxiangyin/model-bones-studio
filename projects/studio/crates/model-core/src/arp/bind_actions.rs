//! ARP 3.1 对象级 modifier/finalize/parent 动作（从 `bind_objects` 拆出，保持原路径重导出）。

use super::bind_objects::{
    BindEngine, BindModifier, BindObject, BindPrefs, BindScene, BindState, ModifierType,
    PosePosition,
};
use anyhow::{Context, Result, ensure};

fn modifier_index(modifiers: &[BindModifier], name: &str) -> Option<usize> {
    modifiers.iter().position(|modifier| modifier.name == name)
}

/// `bpy.ops.object.modifier_move_up`：每次上移一格，原版循环上限 50 次。
fn move_modifier_to_top(modifiers: &mut Vec<BindModifier>, name: &str, max_steps: usize) -> Result<()> {
    let mut index = modifier_index(modifiers, name)
        .with_context(|| format!("modifier 不存在：{name}"))?;
    let mut attempts = 0usize;
    while index > 0 && attempts < max_steps {
        attempts += 1;
        let modifier = modifiers.remove(index);
        modifiers.insert(index - 1, modifier);
        index -= 1;
    }
    Ok(())
}

fn ensure_armature_modifiers(
    object: &mut BindObject,
    state: &BindState,
    preserve_volume: bool,
) {
    if state.bind_rig_add && modifier_index(&object.modifiers, "rig_add").is_none() {
        object
            .modifiers
            .push(BindModifier::new_armature("rig_add", state.rig_add.clone()));
    }
    if state.bind_rig {
        if let Some(index) = modifier_index(&object.modifiers, "rig") {
            let modifier = &mut object.modifiers[index];
            if modifier.object.is_none() {
                modifier.object = state.rig.clone();
            }
        } else {
            let mut modifier = BindModifier::new_armature("rig", state.rig.clone());
            modifier.use_deform_preserve_volume = preserve_volume;
            modifier.show_in_editmode = true;
            modifier.show_on_cage = true;
            object.modifiers.push(modifier);
        }
    }
}

/// MIRROR 逐个上移：按原版在变更中的 collection 上顺序迭代（后者最终在更上层）。
fn move_mirrors_to_top(modifiers: &mut Vec<BindModifier>) -> Result<()> {
    let mut index = 0usize;
    while index < modifiers.len() {
        if modifiers[index].kind == ModifierType::Mirror {
            let name = modifiers[index].name.clone();
            move_modifier_to_top(modifiers, &name, 50)?;
        }
        index += 1;
    }
    Ok(())
}

/// 原版 `add_armature_modifiers(self, remove_current=False)`（13464–13511）。
pub fn add_armature_modifiers(
    scene: &mut BindScene,
    state: &BindState,
    remove_current: bool,
) -> Result<()> {
    let active_name = scene.active.clone().context("add_armature_modifiers 需要活动对象")?;
    let preserve_volume = scene.preserve_volume;
    let object = scene.require_object_mut(&active_name)?;
    if remove_current {
        object.modifiers.retain(|modifier| modifier.kind != ModifierType::Armature);
    }
    ensure_armature_modifiers(object, state, preserve_volume);
    // 原版上移循环不受 bind_rig 条件保护（bind_prepare 恒设 bind_rig=True）。
    move_modifier_to_top(&mut object.modifiers, "rig", 50)?;
    if state.bind_rig_add {
        move_modifier_to_top(&mut object.modifiers, "rig_add", 50)?;
    }
    move_mirrors_to_top(&mut object.modifiers)
}

/// 原版 `bind_finalize(self)`（14259–14273）。
pub fn bind_finalize(scene: &mut BindScene, state: &mut BindState) -> Result<()> {
    if let Some(rig_add) = state.rig_add.clone() {
        // lib/objects.py hide_object: hide_set(True) + hide_viewport=True
        let object = scene.require_object_mut(&rig_add)?;
        object.hidden = true;
        object.hide_viewport = true;
    }
    if let Some(original) = state.rig_original.clone() {
        let rig = state.rig.clone().context("代理骨架缺少 rig")?;
        scene.remove_object(&rig)?;
        state.rig = Some(original.clone());
        for name in &state.obj_to_skin_save {
            let object = scene.require_object_mut(name)?;
            for modifier in &mut object.modifiers {
                if modifier.kind == ModifierType::Armature && modifier.object.is_none() {
                    modifier.object = Some(original.clone());
                }
            }
        }
    }
    scene.deselect_all();
    let rig = state.rig.clone().context("bind_finalize 缺少 rig 对象")?;
    scene.set_active(&rig)?;
    scene.require_object_mut(&rig)?.pose_position = PosePosition::Pose;
    Ok(())
}

/// 原版 `bind_parent(self)`（14274–14287）。
pub fn bind_parent(
    scene: &mut BindScene,
    state: &BindState,
    prefs: &BindPrefs,
) -> Result<()> {
    if !prefs.parent_bound_objects {
        if scene.engine == BindEngine::Vhds {
            for name in &state.obj_to_skin_save {
                let object = scene.require_object_mut(name)?;
                let world = object.matrix_world;
                object.parent = None;
                object.sync_trs_from_world(world);
            }
        }
        return Ok(());
    }
    let rig_name = state.rig.clone().context("bind_parent 缺少 rig 对象")?;
    let rig_world = scene.require_object(&rig_name)?.matrix_world;
    let inverse = rig_world.inverse();
    ensure!(inverse.is_finite(), "rig 世界矩阵不可逆：{rig_name}");
    for name in &state.obj_to_skin_save {
        scene.require_object(name)?;
        scene.deselect_all();
        scene.set_active(name)?;
        scene.set_active(&rig_name)?;
        if name != &rig_name {
            let object = scene.require_object_mut(name)?;
            let world = object.matrix_world;
            // Blender parent_set(type='OBJECT', keep_transform=True)：把 parent_inverse
            // 设为 rig 世界逆矩阵，再把旧世界矩阵写回以保持变换。
            object.parent = Some(rig_name.clone());
            object.parent_type = "OBJECT".to_owned();
            object.parent_inverse = inverse;
            // parent_world * parent_inverse 抵消后 matrix_basis 即旧世界矩阵，
            // Blender 同步重算对象的 location/scale（如原父级带缩放时）。
            object.sync_trs_from_world(world);
        }
    }
    Ok(())
}
