use super::*;

/// 单条手指链（3 节指骨）及其几何量。
struct HandFingerChain {
    bones: [u16; 3],
    segments: [(Vec3, Vec3); 3],
    lengths: [f32; 3],
    radius: f32,
    metacarpal: bool,
}

impl HandFingerChain {
    /// 顶点在链上的座标：`(到折线的距离, 沿链弧长)`。
    ///
    /// 第一段允许负弧长（掌侧），这样掌心到 MCP 的过渡可以沿指轴量。
    /// 距离始终是对**有限**折线的真实距离：若把首段沿轴线无限延伸，整条
    /// 手臂上与指轴共线的顶点都会被误判成「离手指很近」。
    fn coords(&self, point: Vec3) -> (f32, f32) {
        let mut best = (f32::INFINITY, 0.0_f32);
        let mut start = 0.0_f32;
        for (index, (head, tail)) in self.segments.iter().enumerate() {
            let segment = *tail - *head;
            let length = self.lengths[index];
            if length > 1e-9 {
                let direction = segment / length;
                let raw = (point - *head).dot(direction);
                let (distance, along) = if index == 0 && raw < 0.0 {
                    (point.distance(*head), raw)
                } else {
                    let clamped = raw.clamp(0.0, length);
                    (point.distance(*head + direction * clamped), clamped)
                };
                if distance < best.0 {
                    best = (distance, start + along);
                }
            }
            start += length;
        }
        best
    }

    /// 关节混合的轴向权重：从 MCP 向指尖 3 节的分布，和为 1。
    ///
    /// 每道关节用 smoothstep 跨过关节中心，半宽同时受两侧骨长与管半径约束；
    /// 换一只比例不同的手时，混合带自动跟着缩放。
    fn axial_weights(&self, arc: f32) -> [f32; 3] {
        let radius = self.radius.max(1e-5);
        let joint_blend = |previous: f32, next: f32| {
            (0.52 * previous.min(next))
                .min(1.65 * radius)
                .max(0.35 * radius)
        };
        let first_joint = self.lengths[0];
        let second_joint = first_joint + self.lengths[1];
        let blend1 = joint_blend(self.lengths[0], self.lengths[1]);
        let blend2 = joint_blend(self.lengths[1], self.lengths[2]);
        let t1 = smoothstep(first_joint - blend1, first_joint + blend1, arc);
        let t2 = smoothstep(second_joint - blend2, second_joint + blend2, arc);
        [1.0 - t1, t1 * (1.0 - t2), t1 * t2]
    }

    fn proximal_blend(&self) -> f32 {
        let radius = self.radius.max(1e-5);
        (0.55 * self.lengths[0]).min(2.2 * radius).max(0.6 * radius)
    }

    /// 轴向「已经进入这根手指」的比例：MCP 前为 0，MCP 后为 1，中间连续过渡。
    fn mcp_fraction(&self, arc: f32) -> f32 {
        let blend = self.proximal_blend();
        // The first thumb bone starts at the CMC inside the palm. Its
        // free phalanges only start at the next joint (thumb MCP).
        if self.metacarpal {
            let mcp = self.lengths[0];
            smoothstep(0.15 * mcp, mcp + 0.4 * self.lengths[1], arc)
        } else {
            smoothstep(-blend, blend, arc)
        }
    }

    fn free_start(&self) -> f32 {
        if self.metacarpal {
            self.lengths[0] + 0.55 * self.lengths[1]
        } else {
            0.75 * self.lengths[0]
        }
    }

    /// 到指轴的径向衰减：指管与指蹼内为 1，超过约 3.6 倍管半径归 0（掌心/手背）。
    fn radial_fraction(&self, distance: f32) -> f32 {
        let radius = self.radius.max(1e-5);
        1.0 - smoothstep(2.2 * radius, 3.6 * radius, distance)
    }
}

/// 从指骨表收集本侧手指链（按出现顺序：拇指→小指）。缺骨的链跳过。
fn hand_chains(
    weights: &SkinWeights,
    skeleton: &DraftSkeleton,
    suffix: &str,
) -> Vec<HandFingerChain> {
    let mut order: Vec<String> = Vec::new();
    let mut grouped: std::collections::HashMap<String, [Option<u16>; 3]> =
        std::collections::HashMap::new();
    for (name, _, _) in crate::skeleton::finger_bone_segments() {
        let Some(stem) = name.strip_suffix(suffix) else {
            continue;
        };
        let Some((finger, segment)) = stem.rsplit_once('_') else {
            continue;
        };
        let segment: usize = match segment {
            "01" => 0,
            "02" => 1,
            "03" => 2,
            _ => continue,
        };
        let Some(palette_index) = weights.palette.iter().position(|entry| entry == name) else {
            continue;
        };
        if skeleton.bone(name).is_none() {
            continue;
        }
        let entry = grouped.entry(finger.to_string()).or_insert_with(|| {
            order.push(finger.to_string());
            [None; 3]
        });
        entry[segment] = Some(palette_index as u16);
    }
    let mut chains = Vec::with_capacity(order.len());
    for finger in &order {
        let Some(slots) = grouped.get(finger) else {
            continue;
        };
        let (Some(first), Some(second), Some(third)) = (slots[0], slots[1], slots[2]) else {
            continue;
        };
        let bones = [first, second, third];
        let mut segments = [(Vec3::ZERO, Vec3::ZERO); 3];
        let mut lengths = [0.0_f32; 3];
        let mut complete = true;
        for (slot, bone_index) in bones.iter().enumerate() {
            let Some(name) = weights.palette.get(*bone_index as usize) else {
                complete = false;
                break;
            };
            let Some(bone) = skeleton.bone(name) else {
                complete = false;
                break;
            };
            segments[slot] = (bone.head, bone.tail);
            lengths[slot] = (bone.tail - bone.head).length();
        }
        if complete && lengths.iter().all(|&l| l.is_finite() && l > 1e-9) {
            chains.push(HandFingerChain {
                bones,
                segments,
                lengths,
                radius: 0.0,
                metacarpal: finger == "thumb",
            });
        }
    }
    chains
}

/// A node is one physical point, shared by UV/normal splits. Only triangle
/// edges connect nodes: close but separate skins cannot exchange weights.
struct HandSurface {
    points: Vec<Vec3>,
    edges: Vec<Vec<(usize, f32)>>,
    vertices: Vec<(usize, usize)>,
}

impl HandSurface {
    fn new(mesh: &BodyMesh, gated: &[usize], cell: f32) -> Self {
        let mut ids = HashMap::new();
        let mut points = Vec::new();
        let mut vertices = Vec::new();
        let mut nodes = vec![usize::MAX; mesh.positions.len()];
        for &v in gated {
            let Some(&point) = mesh.positions.get(v) else {
                continue;
            };
            let key = (point / cell).round().as_i64vec3();
            let node = *ids.entry(key).or_insert_with(|| {
                points.push(point);
                points.len() - 1
            });
            nodes[v] = node;
            vertices.push((v, node));
        }
        let mut edges = vec![Vec::new(); points.len()];
        for triangle in &mesh.triangles {
            let [a, b, c] = triangle.map(|v| nodes[v as usize]);
            for (u, v) in [(a, b), (b, c), (c, a)] {
                if u == v || u == usize::MAX || v == usize::MAX {
                    continue;
                }
                let length = points[u].distance(points[v]);
                edges[u].push((v, length));
                edges[v].push((u, length));
            }
        }
        for list in &mut edges {
            list.sort_unstable_by_key(|e| e.0);
            list.dedup_by_key(|e| e.0);
        }
        Self {
            points,
            edges,
            vertices,
        }
    }

    /// Multi-source shortest paths from unambiguous skin on each finger.
    /// Nonnegative finite f32 distances sort in the same order as their bits.
    fn distances(&self, chains: &[HandFingerChain]) -> Vec<Vec<f32>> {
        use std::cmp::Reverse;
        let mut distances = vec![vec![f32::INFINITY; self.points.len()]; chains.len()];
        for (v, &point) in self.points.iter().enumerate() {
            let mut best = (f32::INFINITY, 0, 0.0);
            let mut second = f32::INFINITY;
            for (i, chain) in chains.iter().enumerate() {
                let (d, arc) = chain.coords(point);
                if d < best.0 {
                    second = best.0;
                    best = (d, i, arc);
                } else {
                    second = second.min(d);
                }
            }
            let (d, i, arc) = best;
            if arc >= chains[i].free_start() && d < 1.6 * chains[i].radius && 1.5 * d < second {
                distances[i][v] = 0.0;
            }
        }
        // On coarse meshes a finger may have no high-confidence seed at
        // all. Keep its geometric fallback eligible, even if another digit
        // on the same palm was seeded. A constant field adds no false source.
        for field in &mut distances {
            let mut queue = std::collections::BinaryHeap::new();
            for (v, &d) in field.iter().enumerate() {
                if d == 0.0 {
                    queue.push(Reverse((d.to_bits(), v)));
                }
            }
            if queue.is_empty() {
                field.fill(f32::MAX);
                continue;
            }
            while let Some(Reverse((bits, v))) = queue.pop() {
                let d = f32::from_bits(bits);
                if d > field[v] {
                    continue;
                }
                for &(other, length) in &self.edges[v] {
                    let next = d + length;
                    if next < field[other] {
                        field[other] = next;
                        queue.push(Reverse((next.to_bits(), other)));
                    }
                }
            }
        }
        distances
    }
}

/// Use surface distance to separate fingers. Around the knuckles blend only
/// where two fronts actually meet. Disconnected, unseeded pieces (e.g. nails)
/// fall back to the nearest axis. Never borrow MCP strength from another digit.
fn hand_slot(
    point: Vec3,
    node: usize,
    chains: &[HandFingerChain],
    distances: &[Vec<f32>],
    path_limit: f32,
    hand: u16,
) -> [crate::skinning::Influence; 4] {
    let mut slot = [crate::skinning::Influence {
        bone: 0,
        weight: 0.0,
    }; 4];
    let mut claims = Vec::with_capacity(chains.len());
    let mut nearest = f32::INFINITY;
    let seeded = distances.iter().any(|field| field[node] < f32::MAX);
    for (i, chain) in chains.iter().enumerate() {
        let (d, arc) = chain.coords(point);
        let path = distances[i][node];
        // Cap the path term for a missing seed or disconnected patch.
        let cost = d + path.min(path_limit) * 0.6;
        if !path.is_finite() && seeded {
            claims.push((f32::INFINITY, d, arc));
            continue;
        }
        nearest = nearest.min(cost);
        claims.push((cost, d, arc));
    }
    let mut merged = Vec::with_capacity(6);
    let mut sum = 0.0;
    for (chain, (cost, d, arc)) in chains.iter().zip(claims) {
        let share = 1.0 - smoothstep(0.0, chain.radius * 1.3, cost - nearest);
        if share <= 0.0 {
            continue;
        }
        sum += share;
        let finger = chain.mcp_fraction(arc) * chain.radial_fraction(d);
        let mut axial = chain.axial_weights(arc);
        if chain.metacarpal {
            // The fleshy web is still part of the thenar pad. It follows
            // opposition but should not fold sharply about the thumb MCP.
            let pad = 1.0 - smoothstep(chain.lengths[0], chain.free_start(), arc);
            let transfer = axial[1] * pad;
            axial[0] += transfer;
            axial[1] -= transfer;
        }
        for (bone, part) in chain.bones.into_iter().zip(axial) {
            merged.push((bone, share * finger * part));
        }
    }
    let palm = sum - merged.iter().map(|e| e.1).sum::<f32>();
    merged.push((hand, palm));
    write_influences(&mut slot, merged);
    slot
}

/// Rebuild the hand region after the whole-body solver, preserving its
/// boundary and the four-influence contract used by GPU skinning and export.
pub(in super::super) fn apply_hand_weight_rules(
    weights: &mut SkinWeights,
    body_mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
) -> (usize, usize) {
    let mut rebuilt_counts = (0_usize, 0_usize);
    let adjacency = std::cell::LazyCell::new(|| {
        crate::skinning::build_adjacency(body_mesh, body_mesh.positions.len())
    });
    let height = skeleton.character_height.max(1e-3);
    // 同位置焊接网格按角色身高定标（H=7 时约 1e-4）。
    let weld_cell = (height * 1.5e-5).max(1e-6);
    for (side_index, left) in [true, false].into_iter().enumerate() {
        let suffix = if left { "_l" } else { "_r" };
        let hand_name = if left {
            BoneName::HandL.as_str()
        } else {
            BoneName::HandR.as_str()
        };
        let Some(hand_index) = weights.palette.iter().position(|name| name == hand_name) else {
            continue;
        };
        let mut chains = hand_chains(weights, skeleton, suffix);
        if chains.is_empty() {
            continue;
        }
        let Some(region) = crate::skinning::HandRegion::new(body_mesh, skeleton, &adjacency, left)
        else {
            continue;
        };
        // Preserve the forearm blend at the wrist. A solver's leading slot
        // does not decide whether the distal skin belongs to this hand.
        let gated: Vec<usize> = region
            .blend
            .iter()
            .enumerate()
            .filter_map(|(v, &blend)| (blend == Some(1.0)).then_some(v))
            .collect();
        if gated.is_empty() {
            continue;
        }
        // 管半径：每条链取中节/远节附近（弧长越过第一关节）顶点到链距离的中位数。
        let mut samples: Vec<Vec<f32>> = vec![Vec::new(); chains.len()];
        for &vertex in &gated {
            let Some(point) = body_mesh.positions.get(vertex).copied() else {
                continue;
            };
            let mut nearest = (usize::MAX, f32::INFINITY, 0.0_f32);
            for (chain_index, chain) in chains.iter().enumerate() {
                let (distance, arc) = chain.coords(point);
                if distance < nearest.1 {
                    nearest = (chain_index, distance, arc);
                }
            }
            if nearest.0 != usize::MAX && nearest.2 >= chains[nearest.0].lengths[0] {
                samples[nearest.0].push(nearest.1);
            }
        }
        let medians: Vec<Option<f32>> = samples
            .iter_mut()
            .map(|values| {
                if values.len() < 8 {
                    return None;
                }
                values.sort_by(f32::total_cmp);
                Some(values[values.len() / 2])
            })
            .collect();
        let mut known: Vec<f32> = medians
            .iter()
            .flatten()
            .copied()
            .filter(|radius| radius.is_finite() && *radius > 1e-6)
            .collect();
        known.sort_by(f32::total_cmp);
        let global = if known.is_empty() {
            let base: f32 =
                chains.iter().map(|chain| chain.lengths[0]).sum::<f32>() / chains.len() as f32;
            (base * 0.25).max(1e-4)
        } else {
            known[known.len() / 2]
        };
        for (chain, median) in chains.iter_mut().zip(medians.iter()) {
            let radius = median.unwrap_or(global);
            chain.radius = radius.clamp(global * 0.3, global * 2.5).max(1e-5);
        }
        let surface = HandSurface::new(body_mesh, &gated, weld_cell.min(global * 0.005));
        let distances = surface.distances(&chains);
        let mut slots: Vec<_> = surface
            .points
            .iter()
            .enumerate()
            .map(|(v, &p)| hand_slot(p, v, &chains, &distances, 4.5 * global, hand_index as u16))
            .collect();
        // Diffuse only through real edges near the palm. Keep the phalanges
        // independent and preserve their analytic axial transitions.
        let strength: Vec<_> = surface
            .points
            .iter()
            .map(|&p| {
                let mut distal = 0.0f32;
                for chain in &chains {
                    let (d, arc) = chain.coords(p);
                    distal = distal.max(
                        smoothstep(0.8, 1.3, arc / chain.free_start()) * chain.radial_fraction(d),
                    );
                }
                0.65 * (1.0 - distal)
            })
            .collect();
        for _ in 0..5 {
            let mut next = slots.clone();
            for (v, neighbors) in surface.edges.iter().enumerate() {
                let f = strength[v];
                if f <= 0.0 || neighbors.is_empty() {
                    continue;
                }
                let mut merged = Vec::new();
                let mut add = |u: usize, scale: f32| {
                    for inf in slots[u] {
                        merged.push((inf.bone, scale * inf.weight));
                    }
                };
                add(v, 1.0 - f);
                let total = neighbors.iter().map(|e| e.1.recip()).sum::<f32>();
                for &(u, length) in neighbors {
                    add(u, f / (total * length));
                }
                write_influences(&mut next[v], merged);
            }
            slots = next;
        }
        for &(vertex, node) in &surface.vertices {
            weights.per_vertex[vertex] = slots[node];
        }
        if side_index == 0 {
            rebuilt_counts.0 = surface.vertices.len();
        } else {
            rebuilt_counts.1 = surface.vertices.len();
        }
    }
    rebuilt_counts
}
