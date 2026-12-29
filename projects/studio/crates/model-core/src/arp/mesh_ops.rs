//! Blender 顶点组清理 / ARP fix_verts / 网格边构造（阶段 3.3 可复用算子）。

use super::weight_mesh::{VGroupMesh, WeightMode};
use std::collections::HashSet;

/// Blender `vgroup_parray_remove_zero`（object_vgroup.cc 364–396）：
/// 逐顶点逆序扫描成员，`weight <= limit` 时按 `BKE_defvert_remove_group` 末尾 swap 删除。
pub fn vertex_group_clean(mesh: &mut VGroupMesh, limit: f32, keep_single: bool) {
    for row in &mut mesh.memberships {
        let mut j = row.len();
        while j > 0 {
            j -= 1;
            if keep_single && row.len() == 1 {
                break;
            }
            if row[j].1 <= limit {
                row.swap_remove(j);
            }
        }
    }
}

/// ARP `_bind_to_rig` fix_verts（auto_rig.py 14713–14743）两遍修补：
/// 空权顶点按 edge 顺序找首个有权邻居，复制邻居全部组并标记已修。
pub fn fix_missing_weights(mesh: &mut VGroupMesh, edges: &[[u32; 2]]) -> usize {
    let mut total_fixed = 0usize;
    for _ in 0..2 {
        let mut fixed_weight_verts: Vec<usize> = Vec::new();
        for v in 0..mesh.vertices.len() {
            if !mesh.memberships[v].is_empty() {
                continue;
            }
            let mut vert_is_fixed = false;
            for edge in edges {
                if vert_is_fixed {
                    break;
                }
                if edge[0] as usize != v && edge[1] as usize != v {
                    continue;
                }
                for &raw in edge {
                    let new_vert = raw as usize;
                    if mesh.memberships[new_vert].is_empty() {
                        continue;
                    }
                    if fixed_weight_verts.contains(&v) {
                        continue;
                    }
                    let groups = mesh.memberships[new_vert].clone();
                    for (grp_idx, grp_weight) in groups {
                        mesh.set_weight(v, grp_idx, grp_weight, WeightMode::Replace);
                        vert_is_fixed = true;
                    }
                    fixed_weight_verts.push(v);
                }
            }
        }
        total_fixed += fixed_weight_verts.len();
    }
    total_fixed
}

/// 面角首次出现顺序生成无向边（顶点对按 `(min, max)` 规范化）。
/// 仅作缺少 Blender 现成边表时的后备；`fix_missing_weights` 的邻接顺序以输入边表为准。
pub fn edges_from_faces(faces: &[Vec<u32>]) -> Vec<[u32; 2]> {
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut edges = Vec::new();
    for face in faces {
        for i in 0..face.len() {
            let a = face[i];
            let b = face[(i + 1) % face.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                edges.push([key.0, key.1]);
            }
        }
    }
    edges
}
