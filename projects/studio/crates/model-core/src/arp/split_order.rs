//! Blender 5.2 网格边表顺序与 `mesh.separate(type='LOOSE')` 连通块顺序。
//!
//! 原版 ARP Split Parts 对副本执行 `separate(LOOSE)` 逐块骨热，再 join 回副本并用
//! `data_transfer(NEAREST)` 写回身体。join 后的源顶点顺序决定源网格与同位置重复顶点
//! 的候选权重（原版用评估后坐标的浮点漂移打破等距平局，见 3.7 记录）；本模块复刻该顺序：
//! - 边表：`mesh_calc_edges` 按 `v_low` 低位分桶（`parallel_maps` 由面数与 CPU 线程数决定），
//!   桶内保留面角首次出现顺序（Blender 5.2 `mesh_calc_edges.cc`）。
//! - 连通块：BMesh 邻接序 = 网格边表顺序，`BM_mesh_calc_edge_groups_as_arrays` 按顶点升序起点的
//!   边 DFS 生成组；组 0 留在原对象（原顶点升序），其余组按 DFS 顺序，join 按组号拼接。

use std::collections::HashSet;

/// Blender `separate(type='LOOSE')` 后单个连通块（局部顶点序与局部三角形）。
pub struct LoosePart {
    /// 该块在分离对象中的顶点顺序（全局顶点下标）。
    pub vertices: Vec<usize>,
    /// 保留原三角形顺序，索引为该块局部顶点下标。
    pub triangles: Vec<[u32; 3]>,
}

/// Blender 5.2 `mesh_calc_edges` 从面角生成的网格边表顺序。
pub fn blender_mesh_edges(triangles: &[[u32; 3]]) -> Vec<[u32; 2]> {
    let maps = parallel_maps(triangles.len());
    let mask = maps - 1;
    let mut buckets: Vec<Vec<[u32; 2]>> = vec![Vec::new(); maps];
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    for tri in triangles {
        // add_face_edges_to_hash_maps：corner 按 0,1,2 遍历，边为 (prev, vert)。
        let pairs = [(tri[2], tri[0]), (tri[0], tri[1]), (tri[1], tri[2])];
        for (a, b) in pairs {
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                buckets[(key.0 as usize) & mask].push([key.0, key.1]);
            }
        }
    }
    buckets.into_iter().flatten().collect()
}

/// `calc_edges::get_parallel_maps_count`：面数 <1000 单表，否则 `power_of_2_min(min(8, 线程数))`。
fn parallel_maps(face_count: usize) -> usize {
    if face_count < 1000 {
        return 1;
    }
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let capped = threads.min(8).max(1);
    let mut maps = 1;
    while maps * 2 <= capped {
        maps *= 2;
    }
    maps
}

/// 复刻 `separate(LOOSE)` 后各对象顶点顺序与 join 拼接顺序。
pub fn loose_parts(vertex_count: usize, triangles: &[[u32; 3]]) -> Vec<LoosePart> {
    let edges = blender_mesh_edges(triangles);
    let mut adjacency: Vec<Vec<(usize, usize)>> = vec![Vec::new(); vertex_count];
    for (edge_index, edge) in edges.iter().enumerate() {
        let (a, b) = (edge[0] as usize, edge[1] as usize);
        adjacency[a].push((edge_index, b));
        adjacency[b].push((edge_index, a));
    }
    let mut edge_used = vec![false; edges.len()];
    let mut visited = vec![false; vertex_count];
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for start in 0..vertex_count {
        if visited[start] || adjacency[start].is_empty() {
            continue;
        }
        visited[start] = true;
        let mut members = vec![start];
        let mut stack = vec![start];
        while let Some(vertex) = stack.pop() {
            for &(edge_index, other) in &adjacency[vertex] {
                if edge_used[edge_index] {
                    continue;
                }
                edge_used[edge_index] = true;
                if !visited[other] {
                    visited[other] = true;
                    members.push(other);
                    stack.push(other);
                }
            }
        }
        groups.push(members);
    }
    // 组 0 留在原对象，BM_vert_kill 删除其他顶点后保持原顶点升序。
    if let Some(first) = groups.first_mut() {
        first.sort_unstable();
    }
    let mut parts: Vec<LoosePart> = groups
        .into_iter()
        .map(|vertices| LoosePart { vertices, triangles: Vec::new() })
        .collect();
    let mut part_of = vec![usize::MAX; vertex_count];
    let mut local_of = vec![u32::MAX; vertex_count];
    for (part_index, part) in parts.iter().enumerate() {
        for (local_index, &global_index) in part.vertices.iter().enumerate() {
            part_of[global_index] = part_index;
            local_of[global_index] = local_index as u32;
        }
    }
    for tri in triangles {
        let part_index = part_of[tri[0] as usize];
        debug_assert_ne!(part_index, usize::MAX);
        parts[part_index]
            .triangles
            .push(tri.map(|i| local_of[i as usize]));
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_edges_follow_blender_bucket_order() {
        // 面数 <1000 单表：边序 = 面角 (prev, vert) 首次出现顺序。
        let tris = [[18, 14, 8], [3597, 18, 8]];
        assert_eq!(
            blender_mesh_edges(&tris),
            vec![[8, 18], [14, 18], [8, 14], [8, 3597], [18, 3597]]
        );
    }

    #[test]
    fn loose_parts_match_blender_separate_order() {
        // 两个三角形各自连通，顶点交错；组 0 保持升序，组 1 为 BMesh 边 DFS 顺序。
        let tris = [[1, 3, 5], [0, 2, 4]];
        let parts = loose_parts(6, &tris);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].vertices, vec![0, 2, 4]);
        assert_eq!(parts[0].triangles, vec![[0, 1, 2]]);
        assert_eq!(parts[1].vertices, vec![1, 5, 3]);
        assert_eq!(parts[1].triangles, vec![[0, 2, 1]]);
    }
}
