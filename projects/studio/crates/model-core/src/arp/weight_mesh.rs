//! Blender 顶点组语义（`lib/mesh.py` transfer_weight_verts/copy_vgroup 与骨名工具），
//! 供 ARP 身体权重后处理（当前为 `arp::twist_weights`）复用。

use glam::Vec3;

/// `lib/bone_data.py` get_bone_side：普通骨名取末 2 字符，`_dupli_` 骨取末 12 字符。
pub fn bone_side(name: &str) -> &str {
    let n = if name.contains("_dupli_") { 12 } else { 2 };
    let start = name.len().saturating_sub(n);
    name.get(start..).unwrap_or("")
}

/// `lib/bone_data.py` get_bone_base_name：去掉末 2 字符（`_dupli_` 为 12）。
pub fn bone_base_name(name: &str) -> &str {
    let n = if name.contains("_dupli_") { 12 } else { 2 };
    let end = name.len().saturating_sub(n);
    name.get(..end).unwrap_or("")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeightMode {
    Replace,
    Add,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyMethod {
    Operator,
    Raw,
}

/// 顶点 + 顶点组 + 每顶点成员表（成员表保留 Blender `vert.groups` 的插入顺序）。
#[derive(Clone, Debug, Default)]
pub struct VGroupMesh {
    pub vertices: Vec<Vec3>,
    pub groups: Vec<String>,
    pub memberships: Vec<Vec<(usize, f32)>>,
}

impl VGroupMesh {
    pub fn new(vertices: Vec<Vec3>) -> Self {
        let memberships = vec![Vec::new(); vertices.len()];
        Self { vertices, groups: Vec::new(), memberships }
    }

    pub fn group_index(&self, name: &str) -> Option<usize> {
        self.groups.iter().position(|g| g == name)
    }

    pub fn new_group(&mut self, name: &str) -> usize {
        let idx = self.groups.len();
        self.groups.push(name.to_owned());
        idx
    }

    pub fn ensure_group(&mut self, name: &str) -> usize {
        match self.group_index(name) {
            Some(idx) => idx,
            None => self.new_group(name),
        }
    }

    /// 删除组并把其余成员表里的组索引前移，等价 Blender `vertex_groups.remove`。
    pub fn remove_group(&mut self, name: &str) {
        let Some(idx) = self.group_index(name) else {
            return;
        };
        self.groups.remove(idx);
        for row in &mut self.memberships {
            // object_defgroup_remove_object_mode -> BKE_defvert_remove_group：
            // 命中成员用末尾 swap 删除，随后把大于 def_nr 的组索引减一。
            if let Some(pos) = row.iter().position(|&(g, _)| g == idx) {
                row.swap_remove(pos);
            }
            for entry in row.iter_mut() {
                if entry.0 > idx {
                    entry.0 -= 1;
                }
            }
        }
    }

    pub fn weight(&self, vert: usize, group: usize) -> f32 {
        self.memberships[vert]
            .iter()
            .find(|&&(g, _)| g == group)
            .map(|&(_, w)| w)
            .unwrap_or(0.0)
    }

    /// `vertex_groups[g].add([vert], weight, 'REPLACE'|'ADD')`：不存在成员时新建。
    pub fn set_weight(&mut self, vert: usize, group: usize, weight: f32, mode: WeightMode) {
        if let Some(entry) = self.memberships[vert].iter_mut().find(|entry| entry.0 == group) {
            match mode {
                WeightMode::Replace => entry.1 = weight,
                WeightMode::Add => entry.1 = (entry.1 + weight).clamp(0.0, 1.0),
            }
        } else {
            let value = match mode {
                WeightMode::Add => weight.clamp(0.0, 1.0),
                WeightMode::Replace => weight,
            };
            self.memberships[vert].push((group, value));
        }
    }
}

fn transfer_weight(
    mesh: &mut VGroupMesh,
    vert: usize,
    weight: f32,
    group_name: &str,
    targets: &[(String, Vec<String>)],
    use_side: bool,
) {
    let base = if use_side { group_name.to_owned() } else { bone_base_name(group_name).to_owned() };
    let mut side = if use_side { String::new() } else { bone_side(group_name).to_owned() };
    let Some((_, target_names)) = targets.iter().find(|(key, _)| key == &base) else {
        return;
    };
    for target in target_names {
        if target.ends_with(".x") && !use_side {
            let end = side.len().saturating_sub(2);
            side = side.get(..end).unwrap_or("").to_owned();
        }
        let target_name = format!("{target}{side}");
        let group = mesh.ensure_group(&target_name);
        mesh.set_weight(vert, group, weight, WeightMode::Add);
    }
}

/// `lib/mesh.py` transfer_weight_verts：把每个顶点的 `targets[基名]` 权重
/// 用 ADD 累加到目标组（目标缺失时按首次出现顺序创建）。
/// 顶点成员表在操作前做快照，等价原版逐顶点 `grps_dict` 拷贝。
pub fn transfer_weight_verts(
    mesh: &mut VGroupMesh,
    targets: &[(String, Vec<String>)],
    use_side: bool,
) {
    for vert in 0..mesh.vertices.len() {
        if mesh.memberships[vert].is_empty() {
            continue;
        }
        let snapshot: Vec<(String, f32)> = mesh.memberships[vert]
            .iter()
            .filter(|&&(g, _)| g < mesh.groups.len())
            .map(|&(g, w)| (mesh.groups[g].clone(), w))
            .collect();
        for (group_name, weight) in snapshot {
            transfer_weight(mesh, vert, weight, &group_name, targets, use_side);
        }
    }
}

/// `lib/mesh.py` copy_vgroup（`OPERATOR` 与 `RAW` 在权重层面等价）：先删除目标组，
/// 再把源组权重复制到同名的重建组，新建组追加到列表末尾。
pub fn copy_vgroup(
    mesh: &mut VGroupMesh,
    targets: &[(String, Vec<String>)],
    use_side: bool,
    method: CopyMethod,
) {
    let _ = method;
    let snapshot = mesh.groups.clone();
    for source_name in snapshot {
        if mesh.group_index(&source_name).is_none() {
            continue;
        }
        let base = if use_side { source_name.clone() } else { bone_base_name(&source_name).to_owned() };
        let side = if use_side { String::new() } else { bone_side(&source_name).to_owned() };
        let Some((_, target_names)) = targets.iter().find(|(key, _)| key == &base) else {
            continue;
        };
        for target_name in target_names {
            let full = format!("{target_name}{side}");
            if mesh.group_index(&full).is_none() {
                continue;
            }
            mesh.remove_group(&full);
            let source = mesh.group_index(&source_name).expect("copy 源组存在");
            let new_group = mesh.new_group(&full);
            // Blender vgroup_duplicate（vertex_group_copy）只复制源组已有成员，
            // 不为缺失成员补 0；成员新组追加到每顶点 dw 末尾。
            let vertices = mesh.vertices.len();
            for vert in 0..vertices {
                let weight = mesh.memberships[vert]
                    .iter()
                    .find(|&&(g, _)| g == source)
                    .map(|&(_, w)| w);
                if let Some(w) = weight {
                    mesh.set_weight(vert, new_group, w, WeightMode::Replace);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blender_add_saturates_new_and_existing_memberships() {
        let mut mesh = super::VGroupMesh::new(vec![glam::Vec3::ZERO]);
        let group = mesh.ensure_group("test");
        mesh.set_weight(0, group, 1.0286494, super::WeightMode::Add);
        assert_eq!(mesh.memberships[0][0].1, 1.0);
        mesh.set_weight(0, group, 0.93596, super::WeightMode::Replace);
        mesh.set_weight(0, group, 0.064758, super::WeightMode::Add);
        assert_eq!(mesh.memberships[0][0].1, 1.0);
    }

    #[test]
    fn bone_name_helpers_match_arp() {
        assert_eq!(bone_side("c_arm_twist_offset.l"), ".l");
        assert_eq!(bone_base_name("c_arm_twist_offset.l"), "c_arm_twist_offset");
        assert_eq!(bone_side("eyelid_dupli_001.x"), "_dupli_001.x");
        assert_eq!(bone_base_name("eyelid_dupli_001.x"), "eyelid");
    }
}
