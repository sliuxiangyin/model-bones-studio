//! S5 运行时形态键：把 S4 烘焙的稀疏 delta 展开成 GPU 可直接索引的 CSR。
//!
//! ## 为什么不能在着色器里直接用烘焙产物
//!
//! 烘焙 delta 的 `vertex` 是**焊接后**头壳顶点索引（16024 个），而 GPU 顶点缓冲
//! 是**原始** GLB 顶点（头壳 21720 个，按 UV/法线拆点）。两者之间差一层
//! `raw_to_welded`：一个焊接顶点对应若干个原始顶点，它们必须拿到**同一个**
//! delta，否则同一位置的拆点会被拉开缝隙。
//!
//! 所以运行时要把「焊接索引 delta」展开成「GPU 索引 delta」，再按 GPU 顶点
//! 排成 CSR（offsets + entries）。这一步只做一次，结果常驻显存。
//!
//! ## 数据布局
//!
//! ```text
//! offsets: array<u32>          // 长度 = GPU 顶点数 + 1；顶点 i 的条目是 [offsets[i], offsets[i+1])
//! entries: array<vec4<f32>>    // xyz = delta，w = 形索引 + 64 × 阶段 + 法线标记（256）
//! weights: array<f32, 64>      // 每形的当前权重，uniform
//! ```
//!
//! 顶点着色器只遍历**自己那几条**条目，所以不需要「同时激活上限」——§7.1 的
//! 8 形上限是团结引擎移动端的导出约束，不是本运行时的约束。
//!
//! 非头壳顶点的 `offsets[i] == offsets[i+1]`，着色器循环零次即返回零位移，
//! 不需要任何分支判断「这个顶点属不属于头壳」。

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};

use super::morph_bake::MorphSet;

#[path = "jaw_preview.rs"]
pub mod jaw_preview;

#[path = "morph_normals.rs"]
mod morph_normals;
pub use morph_normals::surface_rotations;

/// 第 0 阶段是终点，1..=3 是中间帧相对于线性插值的修正。与 character.wgsl 同步。
pub const MORPH_NORMAL_OFFSET: usize = 4 * MORPH_WEIGHT_SLOTS;

/// uniform 里的形权重槽位数。烘焙导出集是 43 形，64 留出余量。
pub const MORPH_WEIGHT_SLOTS: usize = 64;

/// 展开后的 CSR 形态键表。
#[derive(Clone, Debug)]
pub struct MorphRuntime {
    /// 形名，下标即形索引。
    pub names: Vec<String>,
    /// CSR 偏移，长度 = GPU 顶点数 + 1。
    pub offsets: Vec<u32>,
    /// CSR 条目：`[dx, dy, dz, encoded_id]`。
    pub entries: Vec<[f32; 4]>,
    /// 单个顶点最多的条目数（用于着色器循环上界与诊断）。
    pub max_entries_per_vertex: u32,
    /// 受影响的 GPU 顶点数。
    pub touched_vertices: usize,
}

impl MorphRuntime {
    /// 形名 → 形索引。
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|item| item == name)
    }

    /// 按形名取权重槽位；未知形名返回 `None`。
    pub fn slot_of(&self, name: &str) -> Option<usize> {
        self.index_of(name)
    }

    /// 把稀疏烘焙表展开到 GPU 顶点索引空间。
    ///
    /// * `raw_to_welded` — 头壳原始顶点（相对 `gpu_base`）→ 焊接索引。
    /// * `gpu_base` — 头壳在共享顶点缓冲里的起始下标。
    /// * `gpu_vertex_count` — 共享顶点缓冲的总顶点数。
    pub fn build(
        set: &MorphSet,
        raw_to_welded: &[u32],
        gpu_base: usize,
        gpu_vertex_count: usize,
    ) -> Result<Self> {
        let raw_count = raw_to_welded.len();
        anyhow::ensure!(raw_count > 0, "头壳原始顶点数为 0，无法展开形态键");
        anyhow::ensure!(
            gpu_base + raw_count <= gpu_vertex_count,
            "头壳范围 [{gpu_base}, {}) 超出顶点缓冲 {gpu_vertex_count}",
            gpu_base + raw_count
        );

        // 烘焙表的顶点索引是焊接索引：先核对它和当前网格是同一份焊接结果。
        let welded_count = raw_to_welded.iter().copied().max().unwrap_or(0) as usize + 1;
        anyhow::ensure!(
            set.vertex_count == welded_count,
            "烘焙表顶点数 {} 与当前头壳焊接顶点数 {welded_count} 不一致——sidecar 属于另一个模型或网格已变",
            set.vertex_count
        );

        // 每个形：焊接索引 → delta。烘焙表每形的 deltas 已按顶点升序，
        // 这里仍用 HashMap，避免依赖烘焙端未承诺的排序。
        let per_shape: Vec<HashMap<u32, [f32; 3]>> = set
            .shapes
            .iter()
            .map(|shape| {
                shape
                    .deltas
                    .iter()
                    .map(|entry| (entry.vertex, entry.delta))
                    .collect()
            })
            .collect();

        let shape_count = set.shapes.len();
        anyhow::ensure!(
            shape_count <= MORPH_WEIGHT_SLOTS,
            "形数 {shape_count} 超过权重槽位 {MORPH_WEIGHT_SLOTS}"
        );

        // 逐原始顶点收集条目，再转 CSR。
        let mut per_vertex: Vec<Vec<[f32; 4]>> = vec![Vec::new(); raw_count];
        for (raw, &welded) in raw_to_welded.iter().enumerate() {
            let bucket = &mut per_vertex[raw];
            for (shape_index, table) in per_shape.iter().enumerate() {
                if let Some(delta) = table.get(&welded) {
                    bucket.push([delta[0], delta[1], delta[2], shape_index as f32]);
                }
            }
        }

        let mut offsets = Vec::with_capacity(gpu_vertex_count + 1);
        let mut entries: Vec<[f32; 4]> = Vec::new();
        let mut max_entries_per_vertex = 0u32;
        let mut touched_vertices = 0usize;
        for vertex in 0..gpu_vertex_count {
            offsets.push(entries.len() as u32);
            let local = vertex.checked_sub(gpu_base);
            let bucket = match local {
                Some(index) if index < raw_count => &per_vertex[index],
                _ => &[][..],
            };
            if !bucket.is_empty() {
                touched_vertices += 1;
                max_entries_per_vertex = max_entries_per_vertex.max(bucket.len() as u32);
                entries.extend_from_slice(bucket);
            }
        }
        offsets.push(entries.len() as u32);

        Ok(Self {
            names: set.shapes.iter().map(|shape| shape.name.clone()).collect(),
            offsets,
            entries,
            max_entries_per_vertex,
            touched_vertices,
        })
    }

    /// 读 sidecar 并展开。sidecar 不存在时返回 `None`（没有形态键也能正常渲染）。
    pub fn load_for(
        sidecar: &Path,
        raw_to_welded: &[u32],
        gpu_base: usize,
        gpu_vertex_count: usize,
    ) -> Result<Option<Self>> {
        if !sidecar.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(sidecar)
            .with_context(|| format!("读取形态键 sidecar 失败：{}", sidecar.display()))?;
        let set: MorphSet = serde_json::from_str(&text)
            .with_context(|| format!("解析形态键 sidecar 失败：{}", sidecar.display()))?;
        Self::build(&set, raw_to_welded, gpu_base, gpu_vertex_count).map(Some)
    }
}

/// 一组形态键权重，按形名寻址。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MorphState {
    weights: Vec<f32>,
}

impl MorphState {
    pub fn with_shape_count(count: usize) -> Self {
        Self { weights: vec![0.0; count.min(MORPH_WEIGHT_SLOTS)] }
    }

    pub fn weights(&self) -> &[f32] {
        &self.weights
    }

    /// 设一个形的权重（0..=1）。返回是否被接受（未知索引或越界值会被拒绝）。
    pub fn set(&mut self, index: usize, weight: f32) -> bool {
        match self.weights.get_mut(index) {
            Some(slot) if weight.is_finite() => {
                *slot = weight.clamp(0.0, 1.0);
                true
            }
            _ => false,
        }
    }

    pub fn clear(&mut self) {
        self.weights.iter_mut().for_each(|slot| *slot = 0.0);
    }

    /// 是否有任何非零权重。
    pub fn is_rest(&self) -> bool {
        self.weights.iter().all(|weight| *weight == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::morph_bake::{MorphDelta, VertexDelta};

    fn shape(name: &str, deltas: &[(u32, [f32; 3])]) -> MorphDelta {
        MorphDelta {
            name: name.to_string(),
            count: deltas.len(),
            max_displacement: deltas
                .iter()
                .map(|(_, d)| (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
                .fold(0.0, f32::max),
            centroid: [0.0; 3],
            mean_delta: [0.0; 3],
            deltas: deltas
                .iter()
                .map(|(vertex, delta)| VertexDelta { vertex: *vertex, delta: *delta })
                .collect(),
        }
    }

    fn set(shapes: Vec<MorphDelta>, vertex_count: usize) -> MorphSet {
        MorphSet {
            source_pose: String::new(),
            source_weights: String::new(),
            vertex_count,
            bone_count: 0,
            threshold: 0.0,
            shapes,
        }
    }

    /// 一个焊接顶点拆成多个原始顶点时，它们必须拿到**同一个** delta。
    /// 这是展开步骤存在的唯一理由，必须有回归。
    #[test]
    fn split_vertices_share_one_welded_delta() {
        // 原始顶点 0,1 → 焊接 0；原始顶点 2 → 焊接 1。
        let raw_to_welded = [0u32, 0, 1];
        let table = set(
            vec![shape("a", &[(0, [0.1, 0.0, 0.0]), (1, [0.0, 0.2, 0.0])])],
            2,
        );
        let runtime = MorphRuntime::build(&table, &raw_to_welded, 10, 14).unwrap();
        // 头壳在 GPU 缓冲里从 10 开始。
        assert_eq!(runtime.offsets[10], 0);
        assert_eq!(runtime.offsets[11], 1, "原始 0 一个条目");
        assert_eq!(runtime.offsets[12], 2, "原始 1 与原始 0 共享焊接 0 的 delta");
        assert_eq!(runtime.offsets[13], 3);
        // 两条都是同一个焊接顶点的 delta，指向形 0。
        assert_eq!(runtime.entries[0], [0.1, 0.0, 0.0, 0.0]);
        assert_eq!(runtime.entries[1], [0.1, 0.0, 0.0, 0.0]);
        assert_eq!(runtime.entries[2], [0.0, 0.2, 0.0, 0.0]);
        assert_eq!(runtime.touched_vertices, 3);
    }

    /// 头壳范围之外的顶点必须拿到空区间，着色器零次循环即得零位移。
    #[test]
    fn vertices_outside_shell_get_empty_ranges() {
        let raw_to_welded = [0u32];
        let table = set(vec![shape("a", &[(0, [0.5, 0.0, 0.0])])], 1);
        let runtime = MorphRuntime::build(&table, &raw_to_welded, 2, 5).unwrap();
        for vertex in [0, 1, 3, 4] {
            assert_eq!(
                runtime.offsets[vertex], runtime.offsets[vertex + 1],
                "顶点 {vertex} 在头壳之外，区间必须为空"
            );
        }
        assert_eq!(runtime.offsets[2], 0);
        assert_eq!(runtime.offsets[3], 1);
    }

    /// 一个顶点同时受多个形影响时，条目按形索引区分，权重才能各归各。
    #[test]
    fn one_vertex_keeps_one_entry_per_shape() {
        let raw_to_welded = [0u32];
        let table = set(
            vec![
                shape("a", &[(0, [0.1, 0.0, 0.0])]),
                shape("b", &[(0, [0.0, 0.3, 0.0])]),
            ],
            1,
        );
        let runtime = MorphRuntime::build(&table, &raw_to_welded, 0, 1).unwrap();
        assert_eq!(runtime.entries.len(), 2);
        assert_eq!(runtime.entries[0][3], 0.0);
        assert_eq!(runtime.entries[1][3], 1.0);
        assert_eq!(runtime.max_entries_per_vertex, 2);
        assert_eq!(runtime.index_of("b"), Some(1));
        assert_eq!(runtime.index_of("missing"), None);
    }

    /// sidecar 属于别的模型（或网格重焊过）时必须报错，不能静默错位。
    #[test]
    fn vertex_count_mismatch_is_an_error() {
        let raw_to_welded = [0u32, 1];
        let table = set(vec![shape("a", &[(0, [0.1, 0.0, 0.0])])], 5);
        assert!(MorphRuntime::build(&table, &raw_to_welded, 0, 2).is_err());
    }

    /// 头壳范围超出顶点缓冲时必须报错。
    #[test]
    fn shell_range_beyond_buffer_is_an_error() {
        let raw_to_welded = [0u32, 0];
        let table = set(vec![shape("a", &[(0, [0.1, 0.0, 0.0])])], 1);
        assert!(MorphRuntime::build(&table, &raw_to_welded, 4, 5).is_err());
    }

    /// 权重必须夹在 0..=1，且未知索引被拒绝而不是 panic。
    #[test]
    fn morph_state_clamps_and_rejects() {
        let mut state = MorphState::with_shape_count(3);
        assert!(state.is_rest());
        assert!(state.set(0, 0.5));
        assert!(!state.is_rest());
        assert!(state.set(1, 2.0));
        assert_eq!(state.weights()[1], 1.0, "超界权重必须夹到 1");
        assert!(state.set(2, -1.0));
        assert_eq!(state.weights()[2], 0.0, "负权重必须夹到 0");
        assert!(!state.set(9, 0.5), "未知索引必须被拒绝");
        assert!(!state.set(0, f32::NAN), "非有限值必须被拒绝");
        state.clear();
        assert!(state.is_rest());
    }

    // --- 真实资产端到端 ---------------------------------------------------

    fn workspace_root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../workspace")
    }

    fn real_set() -> MorphSet {
        let path = workspace_root().join("characters/nren-12_preview_faceit_morphs.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("missing {}: {error}", path.display()));
        serde_json::from_str(&text).unwrap()
    }

    /// 展开后的 CSR 必须与「逐原始顶点直接查表」逐条一致。
    ///
    /// 这是 S5 唯一的正确性保证：GPU 读到的每个 delta 都必须等于烘焙表里
    /// 该焊接顶点的 delta，且同一焊接顶点的所有拆点拿到同一个值。
    #[test]
    fn real_asset_csr_matches_direct_lookup() {
        let set = real_set();
        // 头壳原始顶点 → 焊接索引（与 loader::head_shell_morph_map 同一来源）。
        let glb = workspace_root().join("characters/nren-12_preview.glb");
        let loaded = crate::loader::load_glb(&glb).unwrap();
        let (gpu_base, raw_to_welded) = crate::loader::head_shell_morph_map(&loaded).unwrap();
        let runtime =
            MorphRuntime::build(&set, &raw_to_welded, gpu_base, loaded.vertices.len()).unwrap();

        assert_eq!(runtime.offsets.len(), loaded.vertices.len() + 1);
        assert!(runtime.offsets.windows(2).all(|pair| pair[0] <= pair[1]), "CSR 偏移必须单调");
        assert_eq!(*runtime.offsets.last().unwrap() as usize, runtime.entries.len());

        // 逐形建表，逐原始顶点核对。
        let mut mismatches = 0usize;
        let mut checked = 0usize;
        for (shape_index, shape) in set.shapes.iter().enumerate() {
            let table: HashMap<u32, [f32; 3]> =
                shape.deltas.iter().map(|entry| (entry.vertex, entry.delta)).collect();
            for (raw, &welded) in raw_to_welded.iter().enumerate() {
                let gpu = gpu_base + raw;
                let begin = runtime.offsets[gpu] as usize;
                let end = runtime.offsets[gpu + 1] as usize;
                let expected = table.get(&welded);
                let got = runtime.entries[begin..end]
                    .iter()
                    .find(|entry| entry[3] as usize == shape_index);
                match (expected, got) {
                    (None, None) => {}
                    (Some(want), Some(entry)) => {
                        checked += 1;
                        if entry[0] != want[0] || entry[1] != want[1] || entry[2] != want[2] {
                            mismatches += 1;
                        }
                    }
                    _ => mismatches += 1,
                }
            }
        }
        assert_eq!(mismatches, 0, "CSR 与直接查表不一致 {mismatches} 处（核对 {checked} 条）");
        assert!(checked > 100_000, "核对样本过少：{checked}");
    }

    /// 头壳之外的 GPU 顶点（身体、头发、衣服、牙、舌）必须完全不受形态键影响。
    #[test]
    fn real_asset_leaves_non_shell_vertices_untouched() {
        let set = real_set();
        let glb = workspace_root().join("characters/nren-12_preview.glb");
        let loaded = crate::loader::load_glb(&glb).unwrap();
        let (gpu_base, raw_to_welded) = crate::loader::head_shell_morph_map(&loaded).unwrap();
        let runtime =
            MorphRuntime::build(&set, &raw_to_welded, gpu_base, loaded.vertices.len()).unwrap();

        for vertex in 0..loaded.vertices.len() {
            let in_shell = (gpu_base..gpu_base + raw_to_welded.len()).contains(&vertex);
            if !in_shell {
                assert_eq!(
                    runtime.offsets[vertex], runtime.offsets[vertex + 1],
                    "头壳外顶点 {vertex} 不应有形态键条目"
                );
            }
        }
        // 头壳内确实有条目，否则这个测试是空转。
        assert!(runtime.touched_vertices > 10_000, "{}", runtime.touched_vertices);
    }
}
