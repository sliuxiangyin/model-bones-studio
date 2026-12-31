//! Auto-Rig Pro 3.1 对象级绑定流程（Blender 场景对象的 Rust 表达）。
//!
//! 本模块定义对象/场景/状态模型，并重导出对象级绑定动作：
//! - `bind_actions`：`add_armature_modifiers`、`bind_finalize`、`bind_parent`。
//! - `bind_cleanup`：`bind_set_collec`、`apply_scale_fix`/`restore_scale_fix`、
//!   `_unbind_to_rig`（`unbind_from_rig`）。
//! - `bind_flow`：`bind_prepare`、`_bind_to_rig` 的 HEAT_MAP 默认对象级流程。

use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use indexmap::IndexMap;

pub use super::bind_actions::{add_armature_modifiers, bind_finalize, bind_parent};
pub use super::bind_cleanup::{
    apply_scale_fix, bind_set_collec, restore_scale_fix, unbind_from_rig, UnbindOptions,
};

/// Blender modifier 类型（对象级流程只区分 ARMATURE / MIRROR）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModifierType {
    Armature,
    Mirror,
    Other(String),
}

impl ModifierType {
    pub fn from_blender(name: &str) -> Self {
        match name {
            "ARMATURE" => Self::Armature,
            "MIRROR" => Self::Mirror,
            other => Self::Other(other.to_owned()),
        }
    }
}

/// Blender modifier 最小状态；非 ARMATURE 的 armature 专用字段保持输入默认值。
#[derive(Clone, Debug, PartialEq)]
pub struct BindModifier {
    pub name: String,
    pub kind: ModifierType,
    pub object: Option<String>,
    pub use_deform_preserve_volume: bool,
    pub show_in_editmode: bool,
    pub show_on_cage: bool,
    pub show_viewport: bool,
    /// `mod.vertex_group`（部分 modifier 用于限定受影响顶点组，解绑时保留该组）。
    pub vertex_group: Option<String>,
}

impl BindModifier {
    /// `obj.modifiers.new(name, "ARMATURE")`：Blender 默认仅 `show_viewport=true`。
    pub fn new_armature(name: &str, object: Option<String>) -> Self {
        Self {
            name: name.to_owned(),
            kind: ModifierType::Armature,
            object,
            use_deform_preserve_volume: false,
            show_in_editmode: false,
            show_on_cage: false,
            show_viewport: true,
            vertex_group: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectType {
    Mesh,
    Armature,
    Other(String),
}

impl ObjectType {
    pub fn from_blender(name: &str) -> Self {
        match name {
            "MESH" => Self::Mesh,
            "ARMATURE" => Self::Armature,
            other => Self::Other(other.to_owned()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PosePosition {
    #[default]
    Pose,
    Rest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BindEngine {
    #[default]
    HeatMap,
    PseudoVoxels,
    Vhds,
    Aas,
}

impl BindEngine {
    pub fn from_blender(name: &str) -> Option<Self> {
        Some(match name {
            "HEAT_MAP" => Self::HeatMap,
            "PSEUDO_VOXELS" => Self::PseudoVoxels,
            "VHDS" => Self::Vhds,
            "AAS" => Self::Aas,
            _ => return None,
        })
    }
}

/// ARP 第二变形模式（`rig.arp_secondary_type`）；首期只走 NONE。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BindSecondary {
    #[default]
    None,
    TwistBased,
    BendyBones,
    Additive,
}

impl BindSecondary {
    pub fn from_blender(name: &str) -> Option<Self> {
        Some(match name {
            "NONE" => Self::None,
            "TWIST_BASED" => Self::TwistBased,
            "BENDY_BONES" => Self::BendyBones,
            "ADDITIVE" => Self::Additive,
            _ => return None,
        })
    }
}

/// 顶点组锁状态（`vertex_group.lock_weight`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindVertexGroup {
    pub name: String,
    pub locked: bool,
}

/// 场景集合（`bpy.data.collections`）；`bind_set_collec` 查父子链接关系。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BindCollection {
    pub name: String,
    pub children: Vec<String>,
    pub objects: Vec<String>,
}

/// Blender 场景对象的最小绑定状态。
#[derive(Clone, Debug)]
pub struct BindObject {
    pub name: String,
    pub kind: ObjectType,
    pub modifiers: Vec<BindModifier>,
    pub parent: Option<String>,
    pub parent_type: String,
    pub parent_inverse: Mat4,
    pub matrix_world: Mat4,
    pub location: Vec3,
    pub scale: Vec3,
    pub pose_position: PosePosition,
    pub hide_viewport: bool,
    /// Blender `hide_get()`（视图层隐藏）；`hide_object` 同时置它与 `hide_viewport`。
    pub hidden: bool,
    pub selected: bool,
    /// 网格 `use_mirror_topology`（绑定准备会置 false）。
    pub use_mirror_topology: bool,
    /// Blender `vertex_groups` 名与锁状态（权重本体在 `VGroupMesh`）。
    pub vertex_groups: Vec<BindVertexGroup>,
    /// 粒子系统上非空 vertex_group 字段（解绑时这些组保留）。
    pub particle_system_vertex_groups: Vec<String>,
    /// `is_proxy` 与 `data.library`：绑定准备时走代理骨架本地化分支。
    pub is_proxy: bool,
    pub library: bool,
}

impl BindObject {
    pub fn new(name: &str, kind: ObjectType) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            modifiers: Vec::new(),
            parent: None,
            parent_type: "OBJECT".to_owned(),
            parent_inverse: Mat4::IDENTITY,
            matrix_world: Mat4::IDENTITY,
            location: Vec3::ZERO,
            scale: Vec3::ONE,
            pose_position: PosePosition::Pose,
            hide_viewport: false,
            hidden: false,
            selected: false,
            use_mirror_topology: false,
            vertex_groups: Vec::new(),
            particle_system_vertex_groups: Vec::new(),
            is_proxy: false,
            library: false,
        }
    }
    pub fn mesh(name: &str) -> Self {
        Self::new(name, ObjectType::Mesh)
    }
    pub fn armature(name: &str) -> Self {
        Self::new(name, ObjectType::Armature)
    }
    /// 无父级时按世界矩阵同步 `location`/`scale`（Blender matrix_basis 的 TRS 分解）。
    pub(crate) fn sync_trs_from_world(&mut self, world: Mat4) {
        self.matrix_world = world;
        self.location = world.w_axis.truncate();
        self.scale = Vec3::new(
            world.x_axis.truncate().length(),
            world.y_axis.truncate().length(),
            world.z_axis.truncate().length(),
        );
    }
}

/// 对象与场景级绑定设置；`objects` 按名字查找（Blender 对象名唯一）。
#[derive(Clone, Debug)]
pub struct BindScene {
    /// Insert in view-layer order, as used by bpy.context.selected_objects.
    pub objects: IndexMap<String, BindObject>,
    pub active: Option<String>,
    pub engine: BindEngine,
    pub voxel_type: super::bind_voxels::PseudoVoxelsType,
    pub voxel_resolution: i32,
    /// Pose-bone selection captured before bind_prepare creates helper bones.
    pub selected_pose_bones: Option<std::collections::BTreeSet<String>>,
    /// `scn.arp_bind_preserve`（auto_rig.py 34454 default=True）。
    pub preserve_volume: bool,
    pub collections: Vec<BindCollection>,
    /// `bpy.data.node_groups` 的 INPUT_ATTRIBUTE 节点输入默认值（解绑保留组）。
    pub node_group_attribute_values: Vec<String>,
}

impl Default for BindScene {
    fn default() -> Self {
        Self {
            objects: IndexMap::new(),
            active: None,
            engine: BindEngine::HeatMap,
            voxel_type: super::bind_voxels::PseudoVoxelsType::Sharp,
            voxel_resolution: 7,
            selected_pose_bones: None,
            preserve_volume: true,
            collections: Vec::new(),
            node_group_attribute_values: Vec::new(),
        }
    }
}

impl BindScene {
    pub fn add_object(&mut self, object: BindObject) {
        self.objects.insert(object.name.clone(), object);
    }
    pub fn object(&self, name: &str) -> Option<&BindObject> {
        self.objects.get(name)
    }

    pub(crate) fn require_object(&self, name: &str) -> Result<&BindObject> {
        self.objects.get(name).with_context(|| format!("对象不存在：{name}"))
    }

    pub(crate) fn require_object_mut(&mut self, name: &str) -> Result<&mut BindObject> {
        self.objects.get_mut(name).with_context(|| format!("对象不存在：{name}"))
    }

    /// Blender `bpy.data.objects.remove(obj, do_unlink=True)`：清除指向该对象的
    /// modifier.object / parent / active 引用；其他对象的世界矩阵与 parent_inverse 不变。
    pub fn remove_object(&mut self, name: &str) -> Result<()> {
        ensure!(self.objects.shift_remove(name).is_some(), "对象不存在：{name}");
        for object in self.objects.values_mut() {
            if object.parent.as_deref() == Some(name) {
                object.parent = None;
            }
            for modifier in &mut object.modifiers {
                if modifier.object.as_deref() == Some(name) {
                    modifier.object = None;
                }
            }
        }
        if self.active.as_deref() == Some(name) {
            self.active = None;
        }
        Ok(())
    }

    /// `bpy.ops.object.select_all(action='DESELECT')`：不改 active。
    pub fn deselect_all(&mut self) {
        for object in self.objects.values_mut() {
            object.selected = false;
        }
    }

    /// `lib/objects.py set_active_object`：设 active 并选中该对象。
    pub fn set_active(&mut self, name: &str) -> Result<()> {
        self.require_object_mut(name)?.selected = true;
        self.active = Some(name.to_owned());
        Ok(())
    }
}

/// `auto_rig_prefs.py`：父级、移除旧骨架 modifier/顶点组默认均 True。
#[derive(Clone, Copy, Debug)]
pub struct BindPrefs {
    pub parent_bound_objects: bool,
    pub remove_existing_arm_mods: bool,
    pub remove_existing_vgroups: bool,
}

impl Default for BindPrefs {
    fn default() -> Self {
        Self {
            parent_bound_objects: true,
            remove_existing_arm_mods: true,
            remove_existing_vgroups: true,
        }
    }
}

/// ARP 绑定操作符的骨架/对象引用状态（对应原版 `self.rig` 等字段）。
#[derive(Clone, Debug)]
pub struct BindState {
    pub rig: Option<String>,
    pub rig_add: Option<String>,
    pub rig_original: Option<String>,
    pub bind_rig: bool,
    pub bind_rig_add: bool,
    pub obj_to_skin_save: Vec<String>,
    pub scale_fixed_objects: Vec<String>,
    pub scale_ratio: f32,
    pub smooth_twists: bool,
    pub secondary: BindSecondary,
}

impl Default for BindState {
    fn default() -> Self {
        Self {
            rig: None,
            rig_add: None,
            rig_original: None,
            bind_rig: false,
            bind_rig_add: false,
            obj_to_skin_save: Vec::new(),
            scale_fixed_objects: Vec::new(),
            scale_ratio: 20.0,
            smooth_twists: false,
            secondary: BindSecondary::None,
        }
    }
}

impl BindState {
    pub fn new(rig: impl Into<String>) -> Self {
        Self { rig: Some(rig.into()), bind_rig: true, ..Self::default() }
    }
}
