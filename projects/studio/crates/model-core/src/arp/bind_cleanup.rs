//! ARP 3.1 对象级绑定收尾与解绑：
//! - `bind_set_collec`(13588–13605)：把待蒙皮对象链接到与 rig 所在 `*_rig` 集合同级的父集合。
//! - `apply_scale_fix` / `restore_scale_fix`(14288–14300)：Scale Fix 的缩放与逆缩放、
//!   非 rig/rig_add 对象清父级保持世界矩阵。
//! - `unbind_from_rig`(对应 `_unbind_to_rig` 14796–14859)：移除 ARMATURE modifier/顶点组、
//!   保留锁定组与 modifier/粒子/节点组引用的组、清除父级保持世界矩阵。

use super::bind_objects::{
    BindObject, BindPrefs, BindScene, BindState, ModifierType, ObjectType,
};
use super::weight_mesh::VGroupMesh;
use anyhow::{Context, Result, ensure};
use glam::Mat4;
use std::collections::BTreeMap;

/// `ard.leg_bones_rig_add`（按原版顺序，不含 side）。
const LEG_BONES_RIG_ADD: [&str; 8] = [
    "c_knee_bend",
    "c_leg_bend_01",
    "c_leg_bend_02",
    "c_ankle_bend",
    "c_thigh_bend_contact",
    "c_thigh_bend_01",
    "c_thigh_bend_02",
    "foot_bend",
];
/// `ard.arm_bones_rig_add`（按原版顺序，不含 side）。
const ARM_BONES_RIG_ADD: [&str; 6] = [
    "c_shoulder_bend",
    "c_arm_bend",
    "c_elbow_bend",
    "c_forearm_bend",
    "c_wrist_bend",
    "hand_bend",
];
/// `ard.spine_bones_rig_add` + `"null_bend.x"`。
const SPINE_BONES_RIG_ADD: [&str; 4] = [
    "c_waist_bend.x",
    "c_waist_bend_end.x",
    "epaules_bend.x",
    "null_bend.x",
];

/// `auto_rig._unbind_to_rig(full_unbind=False)` 选项。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnbindOptions {
    pub full_unbind: bool,
    pub selected_vertices: bool,
    pub selected_bones: bool,
    pub secondary_additive: bool,
}

fn rig_collections(scene: &BindScene, rig: &str) -> Vec<String> {
    scene
        .collections
        .iter()
        .filter(|col| col.objects.iter().any(|obj| obj == rig))
        .map(|col| col.name.clone())
        .collect()
}

/// 原版 `bind_set_collec(self)`（13588–13605）。
pub fn bind_set_collec(scene: &mut BindScene, state: &BindState) -> Result<()> {
    let rig = state.rig.clone().context("bind_set_collec 缺少 rig 对象")?;
    let rig_collecs = rig_collections(scene, &rig);
    if rig_collecs.is_empty() {
        return Ok(());
    }
    for obj_name in &state.obj_to_skin_save {
        if scene.object(obj_name).is_none() {
            continue;
        }
        let targets: Vec<String> = scene
            .collections
            .iter()
            .filter(|col| {
                col.children.iter().any(|child| {
                    if !rig_collecs.contains(child) {
                        return false;
                    }
                    let parts: Vec<&str> = child.split('_').collect();
                    parts.len() == 2 && parts[1] == "rig"
                })
            })
            .map(|col| col.name.clone())
            .collect();
        for target in targets {
            if let Some(col) = scene.collections.iter_mut().find(|col| col.name == target) {
                if !col.objects.iter().any(|obj| obj == obj_name) {
                    col.objects.push(obj_name.clone());
                }
            }
        }
    }
    Ok(())
}

/// 左乘对角缩放 `diag(f,f,f,1)`：等价 Blender 同时把 `location` 与 `scale` 乘 f
/// （对无父级 TRS 矩阵即 T(f·loc)·R·(f·S)）。
fn scale_matrix_xyz(matrix: Mat4, factor: f32) -> Mat4 {
    let mut cols = matrix.to_cols_array_2d();
    for col in &mut cols {
        col[0] *= factor;
        col[1] *= factor;
        col[2] *= factor;
    }
    Mat4::from_cols_array_2d(&cols)
}

/// 原版 `ob.location *= f; ob.scale *= f`（保持 parent/parent_inverse 计算世界矩阵）。
fn scale_object_local(scene: &mut BindScene, name: &str, factor: f32) -> Result<()> {
    let parent = {
        let obj = scene.require_object(name)?;
        match obj.parent.clone() {
            Some(parent_name) => {
                let parent = scene
                    .object(&parent_name)
                    .with_context(|| format!("对象不存在：{parent_name}"))?;
                Some((parent.matrix_world, obj.parent_inverse))
            }
            None => None,
        }
    };
    let obj = scene.require_object_mut(name)?;
    let old_world = obj.matrix_world;
    obj.location *= factor;
    obj.scale *= factor;
    if let Some((parent_world, parent_inverse)) = parent {
        let pre = parent_world * parent_inverse;
        let determinant = pre.determinant();
        obj.matrix_world = if determinant.is_finite() && determinant.abs() > 1e-12 {
            pre * scale_matrix_xyz(pre.inverse() * old_world, factor)
        } else {
            scale_matrix_xyz(old_world, factor)
        };
    } else {
        obj.matrix_world = scale_matrix_xyz(old_world, factor);
    }
    Ok(())
}

/// `_bind_to_rig` 开头 `arp_bind_scale_fix` 分支：待蒙皮对象、rig、rig_add 的
/// location/scale 乘 `scale_ratio` 并记录到 `scale_fixed_objects`（动画 F-Curve 属
/// Blender action 层，本模型不含动画数据）。
pub fn apply_scale_fix(scene: &mut BindScene, state: &mut BindState) -> Result<()> {
    let ratio = state.scale_ratio;
    ensure!(ratio.is_finite() && ratio != 0.0, "scale_ratio 无效：{ratio}");
    let rig = state.rig.clone().context("apply_scale_fix 缺少 rig 对象")?;
    let mut names = state.obj_to_skin_save.clone();
    names.push(rig);
    for name in names {
        scale_object_local(scene, &name, ratio)?;
        state.scale_fixed_objects.push(name);
    }
    if let Some(rig_add) = state.rig_add.clone() {
        scale_object_local(scene, &rig_add, ratio)?;
        state.scale_fixed_objects.push(rig_add);
    }
    Ok(())
}

/// 原版 `restore_scale_fix(self)`（14288–14300）：按记录顺序弹出对象，非 rig/rig_add
/// 先清父级保持世界矩阵，再 location/scale 乘 `1/scale_ratio`。
pub fn restore_scale_fix(scene: &mut BindScene, state: &mut BindState) -> Result<()> {
    let ratio = state.scale_ratio;
    ensure!(ratio.is_finite() && ratio != 0.0, "scale_ratio 无效：{ratio}");
    let factor = 1.0 / ratio;
    let rig = state.rig.clone();
    let rig_add = state.rig_add.clone();
    while !state.scale_fixed_objects.is_empty() {
        let name = state.scale_fixed_objects.remove(0);
        let is_rig = rig.as_deref() == Some(name.as_str())
            || rig_add.as_deref() == Some(name.as_str());
        if !is_rig {
            let obj = scene.require_object_mut(&name)?;
            let world = obj.matrix_world;
            obj.parent = None;
            obj.sync_trs_from_world(world);
        }
        scale_object_local(scene, &name, factor)?;
    }
    Ok(())
}

/// 生成 rig_add 虚拟骨组全名（`.x` 无侧，其余近似两侧 `.l`/`.r`）。
fn rig_add_group_names() -> Vec<String> {
    let mut names = Vec::new();
    for base in LEG_BONES_RIG_ADD
        .iter()
        .chain(ARM_BONES_RIG_ADD.iter())
        .chain(SPINE_BONES_RIG_ADD.iter())
    {
        if base.ends_with(".x") {
            names.push((*base).to_owned());
        } else {
            names.push(format!("{base}.l"));
            names.push(format!("{base}.r"));
        }
    }
    names
}

fn remove_group_everywhere(
    object: &mut BindObject,
    mesh: Option<&mut VGroupMesh>,
    name: &str,
) -> bool {
    let had_object_group = object.vertex_groups.iter().any(|group| group.name == name);
    object.vertex_groups.retain(|group| group.name != name);
    let had_mesh_group = mesh
        .as_deref()
        .map(|mesh| mesh.group_index(name).is_some())
        .unwrap_or(false);
    if let Some(mesh) = mesh {
        mesh.remove_group(name);
    }
    had_object_group || had_mesh_group
}

fn collect_used_groups(object: &BindObject, node_values: &[String]) -> Vec<String> {
    let mut used: Vec<String> = object
        .modifiers
        .iter()
        .filter_map(|modifier| modifier.vertex_group.clone())
        .filter(|name| !name.is_empty())
        .collect();
    used.extend(
        object
            .particle_system_vertex_groups
            .iter()
            .filter(|name| !name.is_empty())
            .cloned(),
    );
    used.extend(node_values.iter().filter(|name| !name.is_empty()).cloned());
    used
}

fn locked_group(object: &BindObject, name: &str) -> bool {
    object
        .vertex_groups
        .iter()
        .find(|group| group.name == name)
        .map(|group| group.locked)
        .unwrap_or(false)
}

fn remove_general_groups(
    object: &mut BindObject,
    mut mesh: Option<&mut VGroupMesh>,
    used: &[String],
) {
    let mut candidates: Vec<String> = object
        .vertex_groups
        .iter()
        .map(|group| group.name.clone())
        .collect();
    if let Some(mesh) = mesh.as_deref() {
        for name in &mesh.groups {
            if !candidates.contains(name) {
                candidates.push(name.clone());
            }
        }
    }
    for name in candidates {
        if locked_group(object, &name) || used.iter().any(|used_name| used_name == &name) {
            continue;
        }
        remove_group_everywhere(object, mesh.as_deref_mut(), &name);
    }
}

fn remove_additive_groups(
    object: &mut BindObject,
    mut mesh: Option<&mut VGroupMesh>,
) -> usize {
    let mut deleted = 0usize;
    for name in rig_add_group_names() {
        if remove_group_everywhere(object, mesh.as_deref_mut(), &name) {
            deleted += 1;
        }
    }
    deleted
}

/// 原版 `_unbind_to_rig(full_unbind=False)`（14796–14859）。
/// 返回原版计数的“已删除添加型虚拟组”数量（仅非 full 分支计数）。
pub fn unbind_from_rig(
    scene: &mut BindScene,
    meshes: &mut BTreeMap<String, VGroupMesh>,
    prefs: &BindPrefs,
    options: &UnbindOptions,
) -> Result<usize> {
    let rig = scene.active.clone().context("_unbind_to_rig 需要活动骨架对象")?;
    scene.require_object(&rig)?;
    let selected: Vec<String> = scene
        .objects
        .values()
        .filter(|object| object.kind == ObjectType::Mesh && object.selected)
        .map(|object| object.name.clone())
        .collect();
    let node_values = scene.node_group_attribute_values.clone();
    let mut deleted_count = 0usize;
    for name in selected {
        scene.set_active(&name)?;
        let object = scene.require_object_mut(&name)?;
        if prefs.remove_existing_arm_mods || options.full_unbind {
            object.modifiers.retain(|modifier| modifier.kind != ModifierType::Armature);
        }
        let used = collect_used_groups(object, &node_values);
        let general = (!options.selected_vertices
            && !options.selected_bones
            && prefs.remove_existing_vgroups)
            || options.full_unbind;
        let mesh = meshes.get_mut(&name);
        if general {
            remove_general_groups(object, mesh, &used);
        } else if !options.secondary_additive {
            deleted_count += remove_additive_groups(object, mesh);
        }
        let world = object.matrix_world;
        object.parent = None;
        object.sync_trs_from_world(world);
    }
    let _ = rig;
    Ok(deleted_count)
}
