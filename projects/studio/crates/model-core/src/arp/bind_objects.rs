//! Auto-Rig Pro 3.1 对象级绑定流程（Blender 场景对象的 Rust 表达）。
//!
//! 已移植（auto_rig.py 3.78.46）：
//! - `add_armature_modifiers`(13464–13511)：`remove_current` 先移除全部 ARMATURE
//!   modifier；新建/补齐 `rig_add` 与 `rig`（新建 `rig` 写
//!   `use_deform_preserve_volume = scn.arp_bind_preserve`、`show_in_editmode`、
//!   `show_on_cage`；已存在且 object 为空只补 object），随后按上限 50 次把
//!   `rig`、`rig_add` 与全部 MIRROR modifier 依次移到 modifier 栈顶。
//! - `bind_finalize`(14259–14273)：隐藏 `rig_add`；代理骨架分支删除代理 `rig`、
//!   把 state.rig 切到 `rig_original`，并对 `obj_to_skin_save` 中 object 为空的
//!   ARMATURE modifier 补目标；清空选择、激活 rig、`pose_position='POSE'`。
//! - `bind_parent`(14274–14287)：偏好 `parent_bound_objects` 开启时逐对象对 rig
//!   执行 `parent_set(type='OBJECT', keep_transform=True)`（`parent_inverse` 设为
//!   `inv(rig.matrix_world)`，再写回旧世界矩阵保持变换）；关闭时仅 VHDS 分支
//!   清除父级并保持世界矩阵，其余引擎直接返回。
//!
//! 尚未包含：`bind_set_collec`、`restore_scale_fix`、`_unbind_to_rig` 及其他
//! `_bind_to_rig` 每对象绑定步；对象只保留这些步骤需要的字段。

use anyhow::{Context, Result, ensure};
use glam::Mat4;
use std::collections::BTreeMap;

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
    pub pose_position: PosePosition,
    pub hide_viewport: bool,
    /// Blender `hide_get()`（视图层隐藏）；`hide_object` 同时置它与 `hide_viewport`。
    pub hidden: bool,
    pub selected: bool,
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
            pose_position: PosePosition::Pose,
            hide_viewport: false, hidden: false, selected: false,
        }
    }
    pub fn mesh(name: &str) -> Self {
        Self::new(name, ObjectType::Mesh)
    }
    pub fn armature(name: &str) -> Self {
        Self::new(name, ObjectType::Armature)
    }
}

/// 对象与场景级绑定设置；`objects` 按名字查找（Blender 对象名唯一）。
#[derive(Clone, Debug)]
pub struct BindScene {
    pub objects: BTreeMap<String, BindObject>,
    pub active: Option<String>,
    pub engine: BindEngine,
    /// `scn.arp_bind_preserve`（auto_rig.py 34454 default=True）。
    pub preserve_volume: bool,
}

impl Default for BindScene {
    fn default() -> Self {
        Self {
            objects: BTreeMap::new(),
            active: None,
            engine: BindEngine::HeatMap,
            preserve_volume: true,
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

    fn require_object(&self, name: &str) -> Result<&BindObject> {
        self.objects.get(name).with_context(|| format!("对象不存在：{name}"))
    }

    fn require_object_mut(&mut self, name: &str) -> Result<&mut BindObject> {
        self.objects.get_mut(name).with_context(|| format!("对象不存在：{name}"))
    }

    /// Blender `bpy.data.objects.remove(obj, do_unlink=True)`：清除指向该对象的
    /// modifier.object / parent / active 引用；其他对象的世界矩阵与 parent_inverse 不变。
    pub fn remove_object(&mut self, name: &str) -> Result<()> {
        ensure!(self.objects.remove(name).is_some(), "对象不存在：{name}");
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

/// `auto_rig_prefs.py`: `parent_bound_objects` default=True。
#[derive(Clone, Copy, Debug)]
pub struct BindPrefs {
    pub parent_bound_objects: bool,
}

impl Default for BindPrefs {
    fn default() -> Self {
        Self { parent_bound_objects: true }
    }
}

/// ARP 绑定操作符的骨架/对象引用状态（对应原版 `self.rig` 等字段）。
#[derive(Clone, Debug, Default)]
pub struct BindState {
    pub rig: Option<String>,
    pub rig_add: Option<String>,
    pub rig_original: Option<String>,
    pub bind_rig: bool,
    pub bind_rig_add: bool,
    pub obj_to_skin_save: Vec<String>,
}

impl BindState {
    pub fn new(rig: impl Into<String>) -> Self {
        Self { rig: Some(rig.into()), bind_rig: true, ..Self::default() }
    }
}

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
                object.matrix_world = world;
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
            object.matrix_world = world;
        }
    }
    Ok(())
}
