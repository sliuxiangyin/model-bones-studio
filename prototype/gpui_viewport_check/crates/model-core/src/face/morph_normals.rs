//! 闭眼时让原始法线跟随局部曲面旋转。按静止位置焊接，避免 UV 缝两侧各算半圈面。
use super::{MORPH_NORMAL_OFFSET, MORPH_WEIGHT_SLOTS, MorphRuntime};
use crate::{face_bones::glb_point_to_sha, face_shell::weld, loader::Vertex};
use glam::{Quat, Vec3, Vec4};

impl MorphRuntime {
    /// 在位置及中间帧修正写入后调用。vertices 是从 base 开始的单个图元，indices 是全局索引。
    pub fn add_blink_normals(&mut self, vertices: &[Vertex], indices: &[u32], base: usize) {
        let slots = [
            self.index_of("eyeBlinkLeft"),
            self.index_of("eyeBlinkRight"),
        ];
        if slots == [None, None] || base.saturating_add(vertices.len()) >= self.offsets.len() {
            return;
        }
        let positions: Vec<_> = vertices
            .iter()
            .map(|v| glb_point_to_sha(v.position.into()))
            .collect();
        let triangles: Vec<_> = indices
            .chunks_exact(3)
            .filter(|tri| {
                tri.iter()
                    .all(|&i| (base..base + vertices.len()).contains(&(i as usize)))
            })
            .map(|tri| [tri[0], tri[1], tri[2]].map(|i| i - base as u32))
            .collect();
        let shell = weld(&positions, &triangles);
        let mesh = &shell.mesh;
        let mut rows = vec![Vec::new(); vertices.len()];
        for slot in slots.into_iter().flatten() {
            let mut motion = vec![[Vec3::ZERO; 4]; mesh.positions.len()];
            let mut staged = false;
            for (raw, &id) in shell.raw_to_welded.iter().enumerate() {
                let i = base + raw;
                for &[x, y, z, code] in
                    &self.entries[self.offsets[i] as usize..self.offsets[i + 1] as usize]
                {
                    let code = code as usize;
                    if code < MORPH_NORMAL_OFFSET && code % MORPH_WEIGHT_SLOTS == slot {
                        let stage = code / MORPH_WEIGHT_SLOTS;
                        motion[id as usize][stage] = Vec3::new(x, y, z);
                        staged |= stage != 0;
                    }
                }
            }
            let mut endpoint = vec![Vec3::ZERO; vertices.len()];
            let samples = if staged { 4 } else { 1 };
            for stage in 0..samples {
                let t = stage as f32 * 0.25;
                let deltas: Vec<_> = motion.iter().map(|d| d[stage] + d[0] * t).collect();
                let rotations = surface_rotations(&mesh.positions, &mesh.triangles, &deltas);
                let code = MORPH_NORMAL_OFFSET + slot + stage * MORPH_WEIGHT_SLOTS;
                for (raw, &id) in shell.raw_to_welded.iter().enumerate() {
                    let normal = glb_point_to_sha(vertices[raw].normal.into());
                    let change = rotations[id as usize] * normal - normal;
                    // 与位置一样，中间帧只存相对于终点线性插值的残差。
                    let delta = change - endpoint[raw] * t;
                    if stage == 0 {
                        endpoint[raw] = change;
                    }
                    if delta.length_squared() > 1e-12 {
                        rows[raw].push([delta.x, delta.y, delta.z, code as f32]);
                    }
                }
            }
        }

        // 仅替换本图元的法线条目，保留位置、睫毛及其他图元的 CSR 数据。
        let old = std::mem::take(&mut self.entries);
        self.entries
            .reserve(old.len() + rows.iter().map(Vec::len).sum::<usize>());
        self.touched_vertices = 0;
        self.max_entries_per_vertex = 0;
        let mut prev = 0;
        for (i, end) in self.offsets.iter_mut().skip(1).enumerate() {
            let next = *end as usize;
            let start = self.entries.len();
            if let Some(row) = i.checked_sub(base).and_then(|raw| rows.get(raw)) {
                self.entries
                    .extend(old[prev..next].iter().copied().filter(|e| {
                        let code = e[3] as usize;
                        code < MORPH_NORMAL_OFFSET
                            || !slots.contains(&Some(code % MORPH_WEIGHT_SLOTS))
                    }));
                self.entries.extend_from_slice(row);
            } else {
                self.entries.extend_from_slice(&old[prev..next]);
            }
            prev = next;
            *end = self.entries.len() as u32;
            let count = self.entries.len() - start;
            self.touched_vertices += usize::from(count != 0);
            self.max_entries_per_vertex = self.max_entries_per_vertex.max(count as u32);
        }
    }
}

/// 面的最短弧旋转用轴角向量表示，按静止面积加权，折回或塌缩的面降低贡献。
pub fn surface_rotations(rest: &[Vec3], triangles: &[[u32; 3]], delta: &[Vec3]) -> Vec<Quat> {
    let mut turns = vec![Vec4::ZERO; rest.len()];
    for tri in triangles {
        let [a, b, c] = tri.map(|i| i as usize);
        let ab = rest[b] - rest[a];
        let ac = rest[c] - rest[a];
        let before = ab.cross(ac);
        let after = (ab + (delta[b] - delta[a])).cross(ac + (delta[c] - delta[a]));
        let area = before.length();
        let mut turn = Vec3::ZERO;
        if before != after && area > 0.0 {
            let from = before / area;
            let to = after.normalize_or_zero();
            let axis = from.cross(to);
            let cos = from.dot(to);
            let angle = axis.length().atan2(cos);
            let weight = area.min(after.length()) * (1.0 + cos).clamp(0.0, 1.0);
            turn = axis.normalize_or_zero() * (angle * weight);
        }
        for i in [a, b, c] {
            turns[i] += turn.extend(area);
        }
    }
    // 再做一轮一环平滑，只平滑旋转，不抹平原模型的硬边或手绘法线。
    let mean = |v: Vec4| {
        if v.w > 0.0 {
            v.truncate() / v.w
        } else {
            Vec3::ZERO
        }
    };
    let local: Vec<_> = turns.iter().copied().map(mean).collect();
    turns.fill(Vec4::ZERO);
    for tri in triangles {
        let ids = tri.map(|i| i as usize);
        let [a, b, c] = ids.map(|i| local[i]);
        let sum = a + b + c;
        for i in ids {
            turns[i] += (sum - local[i]).extend(2.0);
        }
    }
    local
        .into_iter()
        .zip(turns)
        .map(|(v, neighbors)| Quat::from_scaled_axis(v.lerp(mean(neighbors), 0.5)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    #[test]
    fn blink_normals_rotate_authored_splits_and_reconstruct_stages() {
        // GLB XY plane. Raising the third point along GLB +Z rotates about +X in SHA.
        let mut vertices = [Vertex::zeroed(); 4];
        vertices[1].position = Vec3::X.to_array();
        vertices[2].position = Vec3::Y.to_array();
        for v in &mut vertices {
            v.normal = Vec3::Z.to_array();
        }
        vertices[3].normal = [0.6, 0., 0.8];
        let mut rt = MorphRuntime {
            names: vec!["smile".into(), "eyeBlinkRight".into()],
            offsets: vec![0, 1, 1, 1, 4, 4, 5],
            entries: vec![
                [1., 0., 0., 1.],
                [0., -1., 0., 1.],
                [0., 0.5, 0., 129.], // half blink returns to rest
                [0., -1., 0., 0.],
                [2., 0., 0., 1.],
            ],
            touched_vertices: 3,
            max_entries_per_vertex: 3,
        };
        let indices = [0, 1, 2, 1, 2, 3, 1, 1, 1];
        rt.add_blink_normals(&vertices, &indices, 1);
        let snapshot = rt.entries.clone();
        rt.add_blink_normals(&vertices, &indices, 1);
        assert_eq!(rt.entries, snapshot);
        assert_eq!(rt.entries[0], [1., 0., 0., 1.]);
        assert_eq!(rt.entries.last(), Some(&[2., 0., 0., 1.]));
        assert_eq!(rt.touched_vertices, 6);
        assert_eq!(rt.max_entries_per_vertex, 7);
        for (raw, v) in vertices.iter().enumerate() {
            let i = 1 + raw;
            let row = &rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize];
            let normal = glb_point_to_sha(v.normal.into());
            let change = |stage: usize| {
                let code = MORPH_NORMAL_OFFSET + 1 + MORPH_WEIGHT_SLOTS * stage;
                let &[x, y, z, _] = row.iter().find(|e| e[3] == code as f32).unwrap();
                Vec3::new(x, y, z)
            };
            for (stage, height) in [1.0_f32, 0.25, 0., 0.75].into_iter().enumerate() {
                let got = normal + change(0) * (stage as f32 * 0.25) + change(stage);
                let want = Quat::from_rotation_x(height.atan()) * normal;
                assert!(got.distance(want) < 1e-5);
            }
        }
    }
}
