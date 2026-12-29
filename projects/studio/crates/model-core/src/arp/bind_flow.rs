//! ARP 3.1 绑定流程编排（auto_rig.py 3.78.46）：
//! - `bind_prepare`(13954–14259) 非面部/非代理细节之外的路径：收集待蒙皮网格、代理骨架
//!   本地化、rig_add 查找、pose REST、绑定开关、镜像拓扑关闭、改善开关与变形骨准备。
//! - `bind_to_rig`(14323–14796) HEAT_MAP 默认首期路径：`bind_prepare` → 可选 Scale Fix →
//!   逐对象 HEAT_MAP 骨热(Split Parts)+Improve → add_armature_modifiers →
//!   bind_set_collec → bind_finalize → restore_scale_fix → bind_parent。
//! 面部/眼/舌/牙、下巴细化、Apply Shape Keys、Selected Bones/Vertices、Optimize High Res
//! 与 PSEUDO_VOXELS 对象级流程不在本模块首期范围，非默认开关会报明确错误。

use super::bind_cleanup::{apply_scale_fix, bind_set_collec, restore_scale_fix};
use super::bind_heat::{
    bind_mesh_heat, improve_bound_weights, prepare_heat_bind, BindHeatOptions, PreparedHeatBind,
};
use super::bind_objects::{
    add_armature_modifiers, bind_finalize, bind_parent, BindEngine, BindPrefs, BindScene,
    BindState, BindSecondary, ObjectType, PosePosition,
};
use super::edit_rig::EditRig;
use super::twist_weights::TwistInputs;
use super::weight_mesh::VGroupMesh;
use anyhow::{Context, Result, bail, ensure};
use glam::Vec3;
use std::collections::BTreeMap;

/// 首期绑定选项默认值（对应 ARP 场景默认属性：Preserve Volume=true、Improve
/// Twists/Hips/Heels=true、Split Parts=true；Apply Shape Keys/Scale Fix/Selected
/// Bones/Selected Vertices/Optimize High Res=false）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BindOptions {
    pub preserve_volume: bool,
    pub improve_twists: bool,
    pub improve_hips: bool,
    pub improve_heels: bool,
    pub split_parts: bool,
    pub apply_shape_keys: bool,
    pub scale_fix: bool,
    pub selected_bones: bool,
    pub selected_vertices: bool,
    pub optimize_highres: bool,
}

impl Default for BindOptions {
    fn default() -> Self {
        Self {
            preserve_volume: true,
            improve_twists: true,
            improve_hips: true,
            improve_heels: true,
            split_parts: true,
            apply_shape_keys: false,
            scale_fix: false,
            selected_bones: false,
            selected_vertices: false,
            optimize_highres: false,
        }
    }
}

/// 单对象绑定输入：顶点/顶点组与三角形（Blender 世界空间）。
#[derive(Clone, Debug)]
pub struct BindMesh {
    pub mesh: VGroupMesh,
    pub triangles: Vec<[u32; 3]>,
}

impl BindMesh {
    pub fn new(vertices: Vec<Vec3>, triangles: Vec<[u32; 3]>) -> Self {
        Self { mesh: VGroupMesh::new(vertices), triangles }
    }
}

/// `bind_prepare` 返回值：对象清单与 HEAT_MAP 变形骨准备结果。
#[derive(Clone, Debug)]
pub struct BindPrepared {
    pub heat: PreparedHeatBind,
    pub obj_to_skin: Vec<String>,
    pub smooth_twists: bool,
}

/// `bind_to_rig` 返回值（场景/状态与权重本体由调用方传入的 scene/meshes/state 更新）。
#[derive(Clone, Debug)]
pub struct BindOutcome {
    pub obj_to_skin: Vec<String>,
    pub improve_hips: bool,
    pub improve_heels: bool,
    pub smooth_twists: bool,
}

fn get_rig_add(scene: &BindScene, rig_name: &str) -> Option<String> {
    let rig = scene.object(rig_name)?;
    let parent = rig.parent.clone()?;
    scene.object(&parent)?;
    scene
        .objects
        .values()
        .find(|object| {
            object.parent.as_deref() == Some(parent.as_str())
                && object.name.contains("rig_add")
                && !object.name.contains("prop")
        })
        .map(|object| object.name.clone())
}

fn validate_prepare_options(options: &BindOptions) -> Result<()> {
    if options.selected_bones {
        bail!("Selected Bones Only 属首期默认关闭选项，当前尚未实现");
    }
    Ok(())
}

/// 原版 `bind_prepare(self)`（13954–14259）非面部路径。面部/眼睑/嘴唇/下巴辅助骨
/// 按首期剔除范围跳过；代理骨架分支仅做对象本地化与状态切换，骨骼数据沿用同一 EditRig。
pub fn bind_prepare(
    scene: &mut BindScene,
    state: &mut BindState,
    rig: &mut EditRig,
    rig_scale: f32,
    options: &BindOptions,
) -> Result<BindPrepared> {
    validate_prepare_options(options)?;
    let active_name = scene.active.clone().context("bind_prepare 需要活动骨架对象")?;
    let active = scene.require_object(&active_name)?;
    ensure!(active.kind == ObjectType::Armature, "活动对象不是骨架：{active_name}");
    let is_proxy_like = active.is_proxy || active.library;
    let obj_to_skin: Vec<String> = scene
        .objects
        .values()
        .filter(|object| {
            object.kind == ObjectType::Mesh && object.selected
                && !object.hidden && !object.hide_viewport
        })
        .map(|object| object.name.clone())
        .collect();
    let rig_name = if is_proxy_like {
        let original_name = active_name.clone();
        scene.deselect_all();
        scene.set_active(&original_name)?;
        state.rig_original = Some(original_name.clone());
        let local_name = format!("{original_name}_local");
        if scene.object(&local_name).is_none() {
            let mut local = scene.require_object(&original_name)?.clone();
            local.name = local_name.clone();
            local.selected = false;
            local.is_proxy = false;
            local.library = false;
            scene.add_object(local);
            for collection in &mut scene.collections {
                if collection.objects.iter().any(|name| name == &original_name) {
                    collection.objects.push(local_name.clone());
                }
            }
        }
        scene.deselect_all();
        scene.set_active(&local_name)?;
        state.rig = Some(local_name.clone());
        state.rig_add = get_rig_add(scene, &original_name);
        local_name
    } else {
        state.rig = Some(active_name.clone());
        state.rig_add = get_rig_add(scene, &active_name);
        active_name.clone()
    };
    scene.require_object_mut(&rig_name)?.pose_position = PosePosition::Rest;
    let smooth_twists = options.improve_twists && state.secondary != BindSecondary::BendyBones;
    state.smooth_twists = smooth_twists;
    for name in &obj_to_skin {
        scene.require_object_mut(name)?.use_mirror_topology = false;
    }
    if let Some(rig_add) = state.rig_add.clone() {
        let object = scene.require_object_mut(&rig_add)?;
        object.hidden = false;
        object.hide_viewport = false;
    }
    state.bind_rig = true;
    state.bind_rig_add = state.secondary == BindSecondary::Additive;
    scene.set_active(&rig_name)?;
    let heat = prepare_heat_bind(
        rig,
        rig_scale,
        BindHeatOptions {
            improve_hips: options.improve_hips,
            improve_heels: options.improve_heels,
        },
    );
    state.obj_to_skin_save = obj_to_skin.clone();
    Ok(BindPrepared { heat, obj_to_skin, smooth_twists })
}

fn validate_flow_options(scene: &BindScene, options: &BindOptions) -> Result<()> {
    ensure!(
        scene.engine == BindEngine::HeatMap,
        "bind_to_rig 首期仅实现 HEAT_MAP 对象级流程（当前引擎 {:?}）",
        scene.engine
    );
    if options.apply_shape_keys {
        bail!("Apply Shape Keys 属形态键导出范围，首期绑定不启用");
    }
    if options.selected_vertices {
        bail!("Selected Vertices Only 属首期默认关闭选项，当前尚未实现");
    }
    if options.optimize_highres {
        bail!("Optimize High Res 依赖未移植的 Decimate（3.3 未完成项）");
    }
    validate_prepare_options(options)
}

/// 原版 `_bind_to_rig(self, context)`（14323–14796）HEAT_MAP 首期默认路径。
/// 返回每个待蒙皮对象更新后的权重（写入 `meshes`）、对象级 modifier/父级/集合/状态
/// （写入 `scene`/`state`）。
pub fn bind_to_rig(
    scene: &mut BindScene,
    state: &mut BindState,
    rig: &mut EditRig,
    rig_scale: f32,
    meshes: &mut BTreeMap<String, BindMesh>,
    options: &BindOptions,
    prefs: &BindPrefs,
) -> Result<BindOutcome> {
    validate_flow_options(scene, options)?;
    scene.preserve_volume = options.preserve_volume;
    let prepared = bind_prepare(scene, state, rig, rig_scale, options)?;
    if options.scale_fix {
        apply_scale_fix(scene, state)?;
    }
    let twist_inputs = TwistInputs::from_rig(rig);
    for obj_name in prepared.obj_to_skin.clone() {
        let entry = meshes
            .get_mut(&obj_name)
            .with_context(|| format!("待蒙皮对象缺少网格数据：{obj_name}"))?;
        let bound = bind_mesh_heat(
            &entry.mesh.vertices,
            &entry.triangles,
            &prepared.heat,
            options.split_parts,
        )?;
        entry.mesh = bound;
        improve_bound_weights(
            &mut entry.mesh,
            &prepared.heat.bones,
            &twist_inputs,
            &prepared.heat,
            prepared.smooth_twists,
        )?;
        scene.set_active(&obj_name)?;
        add_armature_modifiers(scene, state, false)?;
    }
    bind_set_collec(scene, state)?;
    bind_finalize(scene, state)?;
    restore_scale_fix(scene, state)?;
    bind_parent(scene, state, prefs)?;
    Ok(BindOutcome {
        obj_to_skin: prepared.obj_to_skin,
        improve_hips: prepared.heat.improve_hips,
        improve_heels: prepared.heat.improve_heels,
        smooth_twists: prepared.smooth_twists,
    })
}
