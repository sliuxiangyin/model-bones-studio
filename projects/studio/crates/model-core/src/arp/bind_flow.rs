//! ARP 3.1 绑定流程编排（auto_rig.py 3.78.46）：
//! - `bind_prepare`(13954–14259) 非面部/非代理细节之外的路径：收集待蒙皮网格、代理骨架
//!   本地化、rig_add 查找、pose REST、绑定开关、镜像拓扑关闭、改善开关与变形骨准备。
//! - `bind_to_rig`(14323–14796) HEAT_MAP 默认首期路径：`bind_prepare` → 可选 Scale Fix →
//!   逐对象 HEAT_MAP 骨热(Split Parts)+Improve → add_armature_modifiers →
//!   bind_set_collec → bind_finalize → restore_scale_fix → bind_parent。
//! Optimize High Res 对超阈值三角网格按原版减面并回传。面部/眼/舌/牙、下巴细化、Apply Shape Keys
//! 与 PSEUDO_VOXELS 对象级流程不在本模块首期范围，非默认开关会报明确错误。

use super::bind_cleanup::{apply_scale_fix, bind_set_collec, restore_scale_fix};
use super::bind_heat::{
    bind_mesh_heat, improve_bound_weights, prepare_heat_selection, BindHeatOptions, PreparedHeatBind,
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
    pub highres_threshold: i32,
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
            highres_threshold: 70_000,
        }
    }
}

/// 单对象绑定输入：顶点/顶点组与三角形（Blender 世界空间）。
#[derive(Clone, Debug)]
pub struct BindMesh {
    pub mesh: VGroupMesh,
    pub triangles: Vec<[u32; 3]>,
    pub selection: Option<Vec<bool>>,
}

impl BindMesh {
    pub fn new(vertices: Vec<Vec3>, triangles: Vec<[u32; 3]>) -> Self {
        Self { mesh: VGroupMesh::new(vertices), triangles, selection: None }
    }

    // _bind_to_rig 14367–14376 and 14769–14791. Original groups keep their indices.
    fn restore_selection(&mut self, mut old: VGroupMesh) -> Result<()> {
        let selected = self.selection.as_deref().context("Selected Vertices: missing mask")?;
        ensure!(selected.len() == self.mesh.memberships.len(), "Selected Vertices: topology changed");
        let indices: Vec<_> = self.mesh.groups.iter().map(|name| old.ensure_group(name)).collect();
        for (i, row) in self.mesh.memberships.iter_mut().enumerate() {
            if selected[i] {
                for (group, _) in row.iter_mut() {
                    *group = indices[*group];
                }
            } else {
                *row = std::mem::take(&mut old.memberships[i]);
            }
        }
        self.mesh.groups = old.groups;
        super::mesh_ops::vertex_group_clean(&mut self.mesh, 0.01, false);
        Ok(())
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

fn validate_prepare_options(scene: &BindScene, options: &BindOptions) -> Result<()> {
    if options.selected_bones {
        ensure!(scene.selected_pose_bones.is_some(), "Selected Bones: missing pose selection");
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
    validate_prepare_options(scene, options)?;
    let active_name = scene.active.clone().context("bind_prepare 需要活动骨架对象")?;
    let active = scene.require_object(&active_name)?;
    ensure!(active.kind == ObjectType::Armature, "活动对象不是骨架：{active_name}");
    let is_proxy_like = active.is_proxy || active.library;
    let obj_to_skin: Vec<String> = scene
        .objects
        .values()
        .filter(|object| skin_target(object))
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
    let heat = prepare_heat_selection(
        rig,
        rig_scale,
        BindHeatOptions {
            improve_hips: options.improve_hips,
            improve_heels: options.improve_heels,
        },
        scene.selected_pose_bones.as_ref().filter(|_| options.selected_bones),
    );
    state.obj_to_skin_save = obj_to_skin.clone();
    Ok(BindPrepared { heat, obj_to_skin, smooth_twists })
}

fn validate_flow_options(scene: &BindScene, options: &BindOptions) -> Result<()> {
    ensure!(
        matches!(scene.engine, BindEngine::HeatMap | BindEngine::PseudoVoxels),
        "bind_to_rig 仅支持 HEAT_MAP 和 PSEUDO_VOXELS（当前引擎 {:?}）",
        scene.engine
    );
    if options.apply_shape_keys {
        bail!("Apply Shape Keys 属形态键导出范围，首期绑定不启用");
    }
    validate_prepare_options(scene, options)
}

fn skin_target(object: &super::bind_objects::BindObject) -> bool {
    object.kind == ObjectType::Mesh && object.selected && !object.hidden && !object.hide_viewport
}

fn validate_targets(
    scene: &BindScene,
    meshes: &BTreeMap<String, BindMesh>,
    options: &BindOptions,
) -> Result<()> {
    for object in scene.objects.values().filter(|o| skin_target(o)) {
        let name = &object.name;
        let entry = meshes.get(name).with_context(|| format!("待蒙皮对象缺少网格数据：{name}"))?;
        // BindMesh receives triangular faces. ARP tests the polygon count before splitting.
        if scene.engine == BindEngine::PseudoVoxels {
            ensure!((3..=12).contains(&scene.voxel_resolution), "PSEUDO_VOXELS 精度越界");
            ensure!(!entry.triangles.is_empty() && entry.mesh.vertices.iter().all(|p| p.is_finite())
                && entry.triangles.iter().flatten().all(|&i| (i as usize) < entry.mesh.vertices.len()),
                "PSEUDO_VOXELS: {name} 网格无效");
        } else if requires_proxy(entry, options) {
            ensure!(!entry.triangles.is_empty(), "Decimate: {name} 缺少三角形");
        }
        if options.selected_vertices {
            let mask = entry.selection.as_ref().context("Selected Vertices: missing mask")?;
            ensure!(mask.len() == entry.mesh.vertices.len() && mask.len() == entry.mesh.memberships.len(),
                "Selected Vertices: {name} mask length mismatch");
        }
    }
    Ok(())
}

fn requires_proxy(entry: &BindMesh, options: &BindOptions) -> bool {
    options.optimize_highres && entry.triangles.len() as i64 > i64::from(options.highres_threshold)
}

fn solve_target(
    entry: &BindMesh,
    prepared: &BindPrepared,
    twist_inputs: &TwistInputs,
    options: &BindOptions,
) -> Result<VGroupMesh> {
    use super::weight_transfer::{transfer_vgroup_weights, VertMapping};
    let proxy = requires_proxy(entry, options)
        .then(|| super::decimate::reduce(&entry.mesh.vertices, &entry.triangles))
        .transpose()?;
    let (points, triangles) = match &proxy {
        Some((p, t)) => (p, t),
        None => (&entry.mesh.vertices, &entry.triangles),
    };
    let mut bound = bind_mesh_heat(points, triangles, &prepared.heat, options.split_parts)?;
    improve_bound_weights(
        &mut bound, &prepared.heat.bones, twist_inputs, &prepared.heat, prepared.smooth_twists,
    )?;
    if proxy.is_none() {
        return Ok(bound);
    }
    // auto_rig.py 14643–14667: copy back by name, then clean the destination.
    let faces: Vec<_> = triangles.iter().map(|f| f.to_vec()).collect();
    let mut skin = entry.mesh.clone();
    transfer_vgroup_weights(&bound, &faces, &mut skin, VertMapping::PolyInterpNearest)?;
    super::mesh_ops::vertex_group_clean(&mut skin, 0.01, false);
    Ok(skin)
}

fn joint_proxy(
    scene: &BindScene,
    meshes: &BTreeMap<String, BindMesh>,
    prepared: &BindPrepared,
    twist: &TwistInputs,
) -> Result<(VGroupMesh, Vec<Vec<u32>>)> {
    use super::bind_voxels::{BindVoxelsOptions, solve_proxy};
    let options = BindVoxelsOptions {
        remesh_type: scene.voxel_type,
        resolution: scene.voxel_resolution,
        improve_twists: prepared.smooth_twists,
        improve_hips: prepared.heat.improve_hips,
        improve_heels: prepared.heat.improve_heels,
    };
    // Blender join starts with the last active mesh, then follows view-layer order.
    let (active, rest) = prepared.obj_to_skin.split_last().context("PSEUDO_VOXELS 缺少网格")?;
    let mut points = Vec::new();
    let mut faces = Vec::new();
    for name in std::iter::once(active).chain(rest) {
        let entry = &meshes[name];
        let base = u32::try_from(points.len())?;
        points.extend_from_slice(&entry.mesh.vertices);
        ensure!(points.len() <= u32::MAX as usize, "联合网格顶点过多");
        faces.extend(entry.triangles.iter().map(|tri| tri.map(|i| i + base).to_vec()));
    }
    let mesh = super::poly_mesh::PolyMesh::new(points, faces);
    let (vox, faces, _) = solve_proxy(mesh, &prepared.heat, &options, twist)?;
    Ok((vox, faces))
}

fn transfer_proxy(entry: &BindMesh, vox: &mut VGroupMesh, faces: &[Vec<u32>]) -> Result<VGroupMesh> {
    use super::mesh_ops::{fix_missing_weights, vertex_group_clean};
    use super::weight_transfer::{VertMapping, transfer_vgroup_weights};
    let mut target = entry.mesh.clone();
    transfer_vgroup_weights(vox, faces, &mut target, VertMapping::PolyInterpNearest)?;
    // auto_rig.py 14703–14707 cleans both selected objects before the next transfer.
    vertex_group_clean(&mut target, 0.01, false);
    vertex_group_clean(vox, 0.01, false);
    fix_missing_weights(&mut target, &super::split_order::blender_mesh_edges(&entry.triangles));
    Ok(target)
}

/// 原版 `_bind_to_rig(self, context)`（14323–14796）对象级绑定。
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
    validate_targets(scene, meshes, options)?;
    scene.preserve_volume = options.preserve_volume;
    let prepared = bind_prepare(scene, state, rig, rig_scale, options)?;
    if options.scale_fix {
        apply_scale_fix(scene, state)?;
    }
    let twist_inputs = TwistInputs::from_rig(rig);
    // Original removes each high-res target and appends its duplicate at the end.
    let mut order = prepared.obj_to_skin.clone();
    let mut proxy = if scene.engine == BindEngine::PseudoVoxels {
        Some(joint_proxy(scene, meshes, &prepared, &twist_inputs)?)
    } else {
        order.sort_by_key(|name| requires_proxy(&meshes[name], options));
        None
    };
    for obj_name in order {
        let entry = meshes
            .get_mut(&obj_name)
            .with_context(|| format!("待蒙皮对象缺少网格数据：{obj_name}"))?;
        let bound = match &mut proxy {
            Some((vox, faces)) => transfer_proxy(entry, vox, faces)?,
            None => solve_target(entry, &prepared, &twist_inputs, options)?,
        };
        let old = std::mem::replace(&mut entry.mesh, bound);
        if options.selected_vertices {
            entry.restore_selection(old)?;
        }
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
