//! Blender 编辑骨骼（EditBone）可变骨架模型（阶段 2 起使用）。
//!
//! 与 `ref_rig`（固定 339 骨参考骨拟合）不同，这里允许按名新建骨骼供 ARP 的
//! `set_spine` / `_set_skeleton` 等函数增删与改父级；字段语义与 Blender 编辑模式一致：
//! 赋值 `head` 时相连骨同步父骨 tail，赋值 `tail` 时相连子骨同步 head，改 parent 不移动几何。
//! `reference` 对应 `_append_arp` 转换后的 `Reference` 集合（模板快照里旧层名 `Layer 18`）。

use super::bbone_spline::BboneProps;
use super::math::{ebone_roll_to_vector, mat3_col, normalized, vec_roll_to_mat3, BoneMat3};
use super::template::HumanTemplate;
use glam::Vec3;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct EditBone {
    pub name: String,
    pub parent: Option<usize>,
    pub connect: bool,
    pub deform: bool,
    /// Blender `bbone_segments`（模板默认 1；>1 时热绑定展开为多段）。
    pub bbone_segments: i32,
    /// Blender B-Bone 其他属性（ease/curve/scale/手柄类型）。
    pub bbone: BboneProps,
    pub head: Vec3,
    pub tail: Vec3,
    pub roll: f32,
    /// 是否位于 ARP `Reference` 层（旧模板的 `Layer 18`）。
    pub reference: bool,
}

#[derive(Clone)]
pub struct EditRig {
    bones: Vec<EditBone>,
    lookup: HashMap<String, usize>,
    children: Vec<Vec<usize>>,
}

impl EditRig {
    /// Blender leaves edit mode and recreates the edit list by walking root and
    /// child lists in insertion order. All previous bone indices expire here.
    pub(super) fn rebuild_edit_order(&mut self) {
        let mut lists = vec![Vec::new(); self.bones.len() + 1];
        let root = self.bones.len();
        for (i, bone) in self.bones.iter().enumerate() {
            lists[bone.parent.unwrap_or(root)].push(i);
        }
        let mut stack = lists[root].clone();
        stack.reverse();
        let mut order = Vec::with_capacity(root);
        let mut indices = vec![0; root];
        while let Some(i) = stack.pop() {
            indices[i] = order.len();
            order.push(i);
            stack.extend(lists[i].iter().rev());
        }
        assert_eq!(order.len(), root, "cycle in ARP edit rig");
        self.children.iter_mut().for_each(Vec::clear);
        self.bones = order.into_iter().enumerate().map(|(new, old)| {
            let mut bone = self.bones[old].clone();
            bone.parent = bone.parent.map(|p| indices[p]);
            if let Some(parent) = bone.parent { self.children[parent].push(new); }
            self.lookup.insert(bone.name.clone(), new);
            bone
        }).collect();
    }

    /// 由 human.blend 模板快照建立可编辑骨架（339 骨）。
    pub fn from_template() -> Self {
        let tpl = HumanTemplate::get();
        let mut lookup = HashMap::new();
        let mut bones: Vec<EditBone> = tpl
            .armature
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| {
                lookup.insert(b.name.clone(), i);
                EditBone {
                    name: b.name.clone(),
                    parent: None,
                    connect: b.connect,
                    deform: b.deform,
                    bbone_segments: b.bbone_segments,
                    bbone: b.bbone.clone(),
                    head: Vec3::from_array(b.head),
                    tail: Vec3::from_array(b.tail),
                    roll: b.roll.unwrap_or(0.0),
                    reference: b.collections.iter().any(|c| c == "Reference" || c == "Layer 18"),
                }
            })
            .collect();
        let mut children = vec![Vec::new(); bones.len()];
        for (i, b) in tpl.armature.bones.iter().enumerate() {
            if let Some(parent) = b.parent.as_deref().and_then(|p| lookup.get(p).copied()) {
                bones[i].parent = Some(parent);
                children[parent].push(i);
            }
        }
        let _ = &mut bones;
        Self { bones, lookup, children }
    }

    /// 由 `_match_ref` 后的固定参考骨建立可变骨架（同名拷贝几何与联动字段）。
    pub fn from_ref(ref_rig: &super::ref_rig::RefRig) -> Self {
        let mut rig = Self::from_template();
        for rb in ref_rig.bones() {
            let Some(idx) = rig.index_of(&rb.name) else {
                continue;
            };
            let parent = rb.parent.map(|p| ref_rig.bone(p).name.clone());
            rig.set_state_raw(
                idx,
                rb.head,
                rb.tail,
                rb.roll,
                rb.connect,
                rb.deform,
                parent.as_deref(),
            );
        }
        rig.rebuild_children();
        rig
    }

    pub fn len(&self) -> usize {
        self.bones.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    pub fn bones(&self) -> &[EditBone] {
        &self.bones
    }

    pub fn bone(&self, i: usize) -> &EditBone {
        &self.bones[i]
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.lookup.get(name).copied()
    }

    /// `create_edit_bone(name, deform=...)`：已存在则原样返回（不重置字段）。
    pub fn create_bone(&mut self, name: &str, deform: bool, reference: bool) -> usize {
        if let Some(i) = self.lookup.get(name) {
            return *i;
        }
        let idx = self.bones.len();
        self.bones.push(EditBone {
            name: name.to_string(),
            parent: None,
            connect: false,
            deform,
            bbone_segments: 1,
            bbone: BboneProps::default(),
            head: Vec3::ZERO,
            tail: Vec3::new(0.0, 0.0, 0.1),
            roll: 0.0,
            reference,
        });
        self.lookup.insert(name.to_string(), idx);
        self.children.push(Vec::new());
        idx
    }

    /// 改父级（编辑模式下不移动几何，也不改 use_connect）。
    pub fn set_parent(&mut self, i: usize, parent: Option<usize>) {
        let old = self.bones[i].parent;
        if let Some(p) = old {
            self.children[p].retain(|&c| c != i);
        }
        self.bones[i].parent = parent;
        if let Some(p) = parent {
            if !self.children[p].contains(&i) {
                self.children[p].push(i);
            }
        }
    }

    /// EditBone.use_connect = v：开启且已有父骨时把 head 吸附到父骨 tail（Blender RNA 行为）。
    pub fn set_connect(&mut self, i: usize, connect: bool) {
        if connect {
            if let Some(p) = self.bones[i].parent {
                let parent_tail = self.bones[p].tail;
                self.bones[i].head = parent_tail;
            }
        }
        self.bones[i].connect = connect;
    }

    /// delete_edit_bone：删除骨骼，子骨改挂被删骨的父骨；返回是否删除。
    pub fn remove_bone(&mut self, name: &str) -> bool {
        let Some(i) = self.lookup.remove(name) else {
            return false;
        };
        let removed_parent = self.bones[i].parent;
        self.bones.remove(i);
        for b in self.bones.iter_mut() {
            if b.parent == Some(i) {
                // ED_armature_ebone_remove passes clear_connected=true.
                b.parent = removed_parent;
                b.connect = false;
            }
            if let Some(p) = b.parent {
                if p > i {
                    b.parent = Some(p - 1);
                }
            }
        }
        self.lookup.clear();
        for (idx, b) in self.bones.iter().enumerate() {
            self.lookup.insert(b.name.clone(), idx);
        }
        self.rebuild_children();
        true
    }

    /// `EditBone.head = v`：相连骨把新 head 写到父骨 tail。
    pub fn set_head(&mut self, i: usize, v: Vec3) {
        self.bones[i].head = v;
        if self.bones[i].connect {
            if let Some(p) = self.bones[i].parent {
                self.bones[p].tail = v;
            }
        }
    }

    /// `EditBone.tail = v`：相连子骨把新 head 跟到 v。
    pub fn set_tail(&mut self, i: usize, v: Vec3) {
        self.bones[i].tail = v;
        for c in self.children[i].clone() {
            if self.bones[c].connect {
                self.bones[c].head = v;
            }
        }
    }

    pub fn set_roll(&mut self, i: usize, roll: f32) {
        self.bones[i].roll = roll;
    }

    /// `copy_bone_transforms(bone1, bone2)`：head/tail/roll 复制。
    pub fn copy_transforms(&mut self, from: usize, to: usize) {
        let head = self.bones[from].head;
        let tail = self.bones[from].tail;
        let roll = self.bones[from].roll;
        self.set_head(to, head);
        self.set_tail(to, tail);
        self.set_roll(to, roll);
    }

    /// Blender EditBone 3x3 朝向矩阵（列为 X/Y/Z 轴）。
    pub fn matrix(&self, i: usize) -> BoneMat3 {
        let b = &self.bones[i];
        vec_roll_to_mat3(b.tail - b.head, b.roll)
    }

    pub fn x_axis(&self, i: usize) -> Vec3 {
        mat3_col(&self.matrix(i), 0)
    }

    pub fn y_axis(&self, i: usize) -> Vec3 {
        mat3_col(&self.matrix(i), 1)
    }

    pub fn z_axis(&self, i: usize) -> Vec3 {
        mat3_col(&self.matrix(i), 2)
    }

    /// ARP `align_bone_x_axis`（与 `ref_rig` 相同的迭代两段角度搜索）。
    pub fn align_bone_x_axis(&mut self, i: usize, new_x_axis: Vec3) {
        let bone = &mut self.bones[i];
        bone.roll = super::math::aligned_x_roll(bone.tail - bone.head, bone.roll, new_x_axis);
    }

    /// ARP `align_bone_z_axis`。
    pub fn align_bone_z_axis(&mut self, i: usize, new_z_axis: Vec3) {
        let (new_z, _) = normalized(-(new_z_axis.cross(self.y_axis(i))));
        let angle = self.x_axis(i).dot(new_z).clamp(-1.0, 1.0).acos();
        self.bones[i].roll += angle;
        let dot1 = self.x_axis(i).dot(new_z);
        self.bones[i].roll += -angle * 2.0;
        let dot2 = self.x_axis(i).dot(new_z);
        if dot1 > dot2 {
            self.bones[i].roll += angle * 2.0;
        }
    }

    /// `bpy.ops.armature.calculate_roll(type='POS_Z'|'NEG_Z')`（只选中本骨）。
    pub fn calculate_roll_tangent(&mut self, i: usize, kind: super::ref_rig::TangentRoll) {
        let Some(mut parent) = self.bones[i].parent else {
            return;
        };
        let (dir_a, _) = normalized(self.bones[i].tail - self.bones[i].head);
        let mut vec = loop {
            let pb = &self.bones[parent];
            let (dir_b, _) = normalized(pb.head - pb.tail);
            let (unit, len) = normalized(dir_a.cross(dir_b));
            if len >= 0.00001 {
                break unit;
            }
            match pb.parent {
                Some(p) => parent = p,
                None => return,
            }
        };
        if kind == super::ref_rig::TangentRoll::NegZ {
            vec = -vec;
        }
        let roll = ebone_roll_to_vector(self.bones[i].head, self.bones[i].tail, vec, false);
        self.bones[i].roll = roll;
    }

    pub fn set_deform(&mut self, i: usize, deform: bool) {
        self.bones[i].deform = deform;
    }

    /// 夹具测试装载快照用：不经连接联动直接写入指定字段。
    pub fn set_state_raw(
        &mut self,
        i: usize,
        head: Vec3,
        tail: Vec3,
        roll: f32,
        connect: bool,
        deform: bool,
        parent: Option<&str>,
    ) {
        let parent = parent.and_then(|name| self.index_of(name));
        let b = &mut self.bones[i];
        b.head = head;
        b.tail = tail;
        b.roll = roll;
        b.connect = connect;
        b.deform = deform;
        b.parent = parent;
    }

    /// 按 parent 字段重建 children 列表（配合 `set_state_raw`）。
    pub fn rebuild_children(&mut self) {
        self.children = vec![Vec::new(); self.bones.len()];
        for (i, b) in self.bones.iter().enumerate() {
            if let Some(p) = b.parent {
                self.children[p].push(i);
            }
        }
    }
}
