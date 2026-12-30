//! Blender 编辑骨骼（EditBone）语义的可变参考骨模型。
//!
//! 只承载 `_match_ref` 需要的字段与赋值语义：`head`/`tail`/`roll` 与相连骨的联动
//! （`rna_Armature_editbone_transform_update`），以及 roll 对齐算子
//! （`align_bone_x_axis`/`align_bone_z_axis` 与 `armature.calculate_roll`）。

use super::math::{ebone_roll_to_vector, mat3_col, normalized, vec_roll_to_mat3, BoneMat3};
use super::template::HumanTemplate;
use glam::Vec3;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct RefBone {
    pub name: String,
    pub parent: Option<usize>,
    pub connect: bool,
    pub deform: bool,
    pub head: Vec3,
    pub tail: Vec3,
    pub roll: f32,
}

/// `calculate_roll` 的切线类型；`NegZ` 经源码重映射为 `TAN_POS_Z` 并翻转轴向。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TangentRoll {
    PosZ,
    NegZ,
}

pub struct RefRig {
    bones: Vec<RefBone>,
    lookup: HashMap<String, usize>,
    children: Vec<Vec<usize>>,
}

impl RefRig {
    /// 由 `armature_presets/human.blend` 快照建立可编辑骨架（339 骨）。
    pub fn from_template() -> Self {
        let tpl = HumanTemplate::get();
        let mut lookup = HashMap::new();
        let mut bones: Vec<RefBone> = tpl
            .armature
            .bones
            .iter()
            .enumerate()
            .map(|(i, b)| {
                lookup.insert(b.name.clone(), i);
                RefBone {
                    name: b.name.clone(),
                    parent: None,
                    connect: b.connect,
                    deform: b.deform,
                    head: Vec3::from_array(b.head),
                    tail: Vec3::from_array(b.tail),
                    roll: b.roll.unwrap_or(0.0),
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
        Self { bones, lookup, children }
    }

    pub fn len(&self) -> usize {
        self.bones.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.lookup.get(name).copied()
    }

    pub fn bone(&self, i: usize) -> &RefBone {
        &self.bones[i]
    }

    pub fn bones(&self) -> &[RefBone] {
        &self.bones
    }

    pub fn children_of(&self, i: usize) -> &[usize] {
        &self.children[i]
    }

    /// 递归后代（对应 `select_similar(type='CHILDREN')` 的选取结果，不含自身）。
    pub fn descendants(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack = self.children[i].clone();
        while let Some(c) = stack.pop() {
            out.push(c);
            stack.extend_from_slice(&self.children[c]);
        }
        out
    }

    pub fn head(&self, i: usize) -> Vec3 {
        self.bones[i].head
    }

    pub fn tail(&self, i: usize) -> Vec3 {
        self.bones[i].tail
    }

    pub fn roll(&self, i: usize) -> f32 {
        self.bones[i].roll
    }

    pub fn length(&self, i: usize) -> f32 {
        (self.bones[i].tail - self.bones[i].head).length()
    }

    /// Blender EditBone 的 3x3 朝向矩阵（列为 X/Y/Z 轴）。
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
        for child_idx in 0..self.children[i].len() {
            let c = self.children[i][child_idx];
            if self.bones[c].connect {
                self.bones[c].head = v;
            }
        }
    }

    pub fn set_roll(&mut self, i: usize, roll: f32) {
        self.bones[i].roll = roll;
    }

    pub fn add_roll(&mut self, i: usize, delta: f32) {
        self.bones[i].roll += delta;
    }

    pub fn translate(&mut self, i: usize, offset: Vec3) {
        self.bones[i].head += offset;
        self.bones[i].tail += offset;
    }

    /// 与 EditRig 共用 ARP 两次对轴时的浮点运算顺序。
    pub fn align_bone_x_axis(&mut self, i: usize, new_x_axis: Vec3) {
        let bone = &mut self.bones[i];
        bone.roll = super::math::aligned_x_roll(bone.tail - bone.head, bone.roll, new_x_axis);
    }

    /// ARP `align_bone_z_axis`（f32 精度口径同 `align_bone_x_axis`）。
    pub fn align_bone_z_axis(&mut self, i: usize, new_z_axis: Vec3) {
        let (new_z, _) = normalized(-(new_z_axis.cross(self.y_axis(i))));
        let angle = self.x_axis(i).dot(new_z).clamp(-1.0, 1.0).acos();
        self.add_roll(i, angle);
        let dot1 = self.x_axis(i).dot(new_z);
        self.add_roll(i, -angle * 2.0);
        let dot2 = self.x_axis(i).dot(new_z);
        if dot1 > dot2 {
            self.add_roll(i, angle * 2.0);
        }
    }

    /// `bpy.ops.armature.calculate_roll(type='POS_Z'|'NEG_Z')`（只选中本骨，`axis_only=False`）。
    pub fn calculate_roll_tangent(&mut self, i: usize, kind: TangentRoll) {
        let Some(mut parent) = self.bones[i].parent else {
            return;
        };
        let (dir_a, _) = normalized(self.tail(i) - self.head(i));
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
        if kind == TangentRoll::NegZ {
            vec = -vec;
        }
        let roll = ebone_roll_to_vector(self.head(i), self.tail(i), vec, false);
        self.set_roll(i, roll);
    }

    /// `calculate_roll(type='GLOBAL_POS_Z'|'GLOBAL_NEG_Y')`：对齐到物体空间给定轴。
    pub fn calculate_roll_global_axis(&mut self, i: usize, axis: Vec3) {
        let (vec, _) = normalized(axis);
        let roll = ebone_roll_to_vector(self.head(i), self.tail(i), vec, false);
        self.set_roll(i, roll);
    }

    /// `calculate_roll(type='CURSOR')`：对齐到光标方向。
    pub fn calculate_roll_cursor(&mut self, i: usize, cursor: Vec3) {
        let (rel, len) = normalized(cursor - self.head(i));
        if len == 0.0 {
            return;
        }
        let roll = ebone_roll_to_vector(self.head(i), self.tail(i), rel, false);
        self.set_roll(i, roll);
    }

    /// 供测试/对照：按名取骨。
    pub fn bone_by_name(&self, name: &str) -> Option<&RefBone> {
        self.index_of(name).map(|i| &self.bones[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_builds_connected_chain() {
        let rig = RefRig::from_template();
        assert_eq!(rig.len(), 339);
        let thigh = rig.index_of("thigh_ref.l").unwrap();
        let leg = rig.index_of("leg_ref.l").unwrap();
        assert!(rig.bones[leg].connect);
        assert_eq!(rig.bones[leg].parent, Some(thigh));
        let head_ref = rig.index_of("head_ref.x").unwrap();
        assert_eq!(rig.bones[head_ref].name, "head_ref.x");
    }

    #[test]
    fn connected_bone_assignment_updates_neighbour() {
        let mut rig = RefRig::from_template();
        let parent = rig.index_of("thigh_ref.l").unwrap();
        let child = rig.index_of("leg_ref.l").unwrap();
        let target = Vec3::new(0.2, -0.3, 0.4);
        rig.set_tail(parent, target);
        assert_eq!(rig.head(child), target);
        let moved = Vec3::new(0.25, -0.35, 0.5);
        rig.set_head(child, moved);
        assert_eq!(rig.tail(parent), moved);
        assert_eq!(rig.head(child), moved);
    }

    #[test]
    fn descendants_include_all_fingers_of_hand() {
        let rig = RefRig::from_template();
        let hand = rig.index_of("hand_ref.l").unwrap();
        let names: Vec<&str> = rig
            .descendants(hand)
            .into_iter()
            .map(|i| rig.bones[i].name.as_str())
            .collect();
        assert_eq!(names.len(), 19);
        assert!(names.contains(&"index3_ref.l"));
        assert!(names.contains(&"thumb1_ref.l"));
    }

    #[test]
    fn arm_roll_matches_both_blender_alignment_passes() {
        // Blender 5.2.3, ARP 3.78.46. Seven decimal places lose one template ULP.
        let mut rig = RefRig::from_template();
        let arm = rig.index_of("arm_ref.l").unwrap();
        let target = Vec3::new(-0.32248536, -0.7582394, 0.5666358);
        rig.set_head(arm, Vec3::new(0.17506066, 0.029532457, 1.4960744));
        rig.set_tail(arm, Vec3::new(0.32687303, 0.023832869, 1.2896158));
        assert_eq!(rig.roll(arm), 0.34444323);
        rig.align_bone_x_axis(arm, target);
        assert_eq!(rig.roll(arm), 0.8388559);
        rig.align_bone_x_axis(arm, target);
        assert_eq!(rig.roll(arm), 0.8392371);
    }

    #[test]
    fn template_axes_match_snapshot_values() {
        let rig = RefRig::from_template();
        let foot = rig.index_of("foot_ref.l").unwrap();
        // human.blend 里 foot_ref.l 初始 roll=-pi，X 轴指向 -X。
        assert!((rig.x_axis(foot) - Vec3::NEG_X).length() < 1e-4);
    }
}
