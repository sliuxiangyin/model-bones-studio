//! Face and hand weight rules applied after the generic solver.

use super::*;

pub(super) fn lower_teeth_geometry<'a>(
    part_geometry: &'a [PartGeometry],
    classifications: &[PartClassification],
) -> Option<&'a PartGeometry> {
    classifications
        .iter()
        .position(|entry| entry.kind == PartKind::TeethLower)
        .map(|index| &part_geometry[index])
}

/// 面部前方阈值：下牙包围盒向前延伸进深的 1.2 倍处（口腔后方归颅骨）。
pub(super) fn face_front_limit(min_y: f32, max_y: f32) -> f32 {
    min_y + (max_y - min_y) * 1.2
}

/// P2-1 面部权重规则：头壳按**口裂线**分成上颌与下颌。
///
/// 通用求解器按"最近骨段"分配权重，不知道脸的分区：下颌骨段（髁突→下巴）
/// 从面前穿过，中脸与鼻梁附近的顶点被判给 `jaw`，张嘴时鼻梁被整块拉长。
///
/// 口裂线是**实测的两条唇缘曲线**（`face_shell::LipCurves`），不是一条高度
/// 阈值：实测上唇缘比下唇缘还低 0.001–0.0017（两片唇互相咬合），高度阈值
/// 取哪个值都分不开它们。判据是**缝线两侧**——缝线穿过两片唇之间的空隙，
/// 上唇外皮与腭侧内壁在一侧（→ `head`），下唇外皮与口腔底在另一侧（→ `jaw`）。
/// 缝两端之内改用内壁归属（两源距离竞争得到的「哪张皮」），不再只看缝线
/// 哪一侧：腭侧内壁深处被几何判据误判为下颌的顶点由此改判上颌。
///
/// 规则（全部靠几何，不靠名字）：
/// * 缝线以下且在面部前方 → `jaw`（下唇、口腔底、下巴）。
/// * 缝线以上 → `head`（上唇、腭、鼻、颊、眼周、额）。
/// * 嘴角外侧没有折点，硬切换渐变成软过渡，避免脸颊被撕开。
/// * 口腔后方（下颌角、耳下）保持求解器结果：那是颅骨，不该跟着下颌动。
pub(super) fn apply_face_weight_rules(
    weights: &mut SkinWeights,
    body_mesh: &BodyMesh,
    part_geometry: &[PartGeometry],
    classifications: &[PartClassification],
    body_ranges: &[(u32, usize, usize)],
    sheet: Option<&MouthSheet>,
    raw_to_welded: Option<&[u32]>,
) {
    let Some(lower) = lower_teeth_geometry(part_geometry, classifications) else { return };
    let Some(head_index) = weights
        .palette
        .iter()
        .position(|name| name == BoneName::Head.as_str())
    else {
        return;
    };
    let Some(jaw_index) = weights
        .palette
        .iter()
        .position(|name| name == BoneName::Jaw.as_str())
    else {
        return;
    };
    // 面部前方阈值：下颌角在耳前，y 更靠后。用下牙的进深范围定标。
    let face_front = lower.min.y;
    let front_limit = face_front_limit(face_front, lower.max.y);
    // 退化路径（拿不到唇缘曲线时）：口裂线取下牙顶面，过渡带覆盖到下颌底。
    let head_height = shell_height(body_mesh, body_ranges).max(1e-4);
    let fallback_blend = (head_height * 0.20).max(0.02);

    let Some((_, count, body_base)) = body_ranges.first() else { return };
    for vertex_index in *body_base..(*body_base + count) {
        if vertex_index >= body_mesh.positions.len() {
            break;
        }
        let point = body_mesh.positions[vertex_index];
        // 只管面部前方；口腔后方归颅骨（保持求解器结果）。
        if point.y >= front_limit {
            continue;
        }
        // 规则给出的下颌比例：缝线两侧硬切换，嘴角外侧渐变成软过渡。
        let rule = match (sheet, raw_to_welded) {
            (Some(sheet), Some(map)) => {
                let label = sheet.label(map[vertex_index - *body_base]);
                sheet.jaw_weight(point, label)
            }
            _ => {
                let raw = ((lower.max.z - point.z) / fallback_blend).clamp(0.0, 1.0);
                raw * raw * (3.0 - 2.0 * raw)
            }
        };
        // 靠近 front_limit 时把规则权重交还给求解器，脸颊上不留硬边。
        let fade = smoothstep(front_limit - FRONT_FADE, front_limit, point.y);
        let solver = weights.per_vertex[vertex_index];
        let mut merged: Vec<(u16, f32)> = Vec::with_capacity(6);
        merged.push((jaw_index as u16, rule * (1.0 - fade)));
        merged.push((head_index as u16, (1.0 - rule) * (1.0 - fade)));
        if fade > 0.0 {
            for influence in solver.iter() {
                if influence.weight > 0.0 {
                    merged.push((influence.bone, influence.weight * fade));
                }
            }
        }
        write_influences(&mut weights.per_vertex[vertex_index], merged);
    }
}

/// 合并同名影响、降序排列、保留前 4 个并归一化，写回权重槽。
///
/// 基线检查要求：权重降序、最多 4 个影响、和为 1。
fn write_influences(slot: &mut [crate::skinning::Influence; 4], merged: Vec<(u16, f32)>) {
    let mut combined: Vec<(u16, f32)> = Vec::with_capacity(merged.len());
    for (bone, weight) in merged {
        if weight <= 0.0 {
            continue;
        }
        match combined.iter_mut().find(|entry| entry.0 == bone) {
            Some(entry) => entry.1 += weight,
            None => combined.push((bone, weight)),
        }
    }
    if combined.is_empty() {
        return;
    }
    combined.sort_by(|a, b| b.1.total_cmp(&a.1));
    combined.truncate(4);
    let sum: f32 = combined.iter().map(|entry| entry.1).sum();
    if sum <= 0.0 {
        return;
    }
    for (index, influence) in slot.iter_mut().enumerate() {
        match combined.get(index) {
            Some((bone, weight)) => {
                *influence = crate::skinning::Influence { bone: *bone, weight: *weight / sum };
            }
            None => *influence = crate::skinning::Influence { bone: 0, weight: 0.0 },
        }
    }
}

/// P2-6 眉周皮肤衰减带：以眉骨线段为轴，眉头（内端）衰减窄、眉尾宽。
struct BrowBand {
    head: Vec3,
    tail: Vec3,
    inner_radius: f32,
    outer_radius: f32,
}

impl BrowBand {
    fn new(spec: &FacialBoneSpec) -> Self {
        // 眉部件高度约为骨长的 1/4；用它当垂直衰减半径，避免按全身尺度猜。
        let span = (spec.tail - spec.head).length();
        let radius = (span * 0.28).clamp(0.025, 0.07);
        Self {
            head: spec.head,
            tail: spec.tail,
            inner_radius: radius * 0.8,
            outer_radius: radius * 1.15,
        }
    }

    fn weight(&self, point: Vec3) -> f32 {
        let axis = self.tail - self.head;
        let length_sq = axis.length_squared();
        if length_sq < 1e-10 {
            return 0.0;
        }
        let along = (point - self.head).dot(axis) / length_sq;
        if along < -0.15 || along > 1.15 {
            return 0.0;
        }
        let t = along.clamp(0.0, 1.0);
        let closest = self.head + axis * t;
        let radius = self.inner_radius + (self.outer_radius - self.inner_radius) * t;
        // 眉线附近先持平在 0.75，再向外衰减；否则小权重会在 4 槽截断时丢失，
        // 结果是眉毛动、皮肤不动。
        let radial = 1.0 - smoothstep(radius * 0.45, radius, point.distance(closest));
        // 两端留 50% 权重，避免眉毛端点动、眉头皮肤完全不动而撕裂。
        let ends = 0.5 + 0.5 * smoothstep(0.0, 0.15, t) * (1.0 - smoothstep(0.85, 1.0, t));
        (0.75 * radial * ends).clamp(0.0, 0.8)
    }
}

/// P2-6：把通用求解器撒到全脸的眉骨权重清掉，只在眉线附近的头壳回填。
///
/// 眉毛部件本身仍由 `face::assign_bones` 刚性挂到 `brow_l/r`；这里管的是
/// 头壳皮肤，保证 `brow_down` / `brow_up` 时不是眉毛在额头上滑动。
pub(super) fn apply_brow_weight_rules(
    weights: &mut SkinWeights,
    body_mesh: &BodyMesh,
    facial_specs: &[FacialBoneSpec],
    body_ranges: &[(u32, usize, usize)],
) {
    let Some(head_index) = weights.palette.iter().position(|name| name == BoneName::Head.as_str())
    else {
        return;
    };
    let brow_indices: Vec<(BoneName, u16)> = facial_specs
        .iter()
        .filter(|spec| matches!(spec.name, BoneName::BrowL | BoneName::BrowR))
        .filter_map(|spec| {
            weights
                .palette
                .iter()
                .position(|name| name == spec.name.as_str())
                .map(|index| (spec.name, index as u16))
        })
        .collect();
    if brow_indices.is_empty() {
        return;
    }
    let is_brow = |bone: u16| brow_indices.iter().any(|(_, index)| *index == bone);
    for slot in weights.per_vertex.iter_mut() {
        let mut merged: Vec<(u16, f32)> = slot
            .iter()
            .filter(|influence| influence.weight > 0.0 && !is_brow(influence.bone))
            .map(|influence| (influence.bone, influence.weight))
            .collect();
        if merged.is_empty() {
            merged.push((head_index as u16, 1.0));
        }
        write_influences(slot, merged);
    }
    let Some((_, count, body_base)) = body_ranges.first().copied() else {
        return;
    };
    for (bone_name, palette_index) in brow_indices {
        let Some(spec) = facial_specs.iter().find(|spec| spec.name == bone_name) else {
            continue;
        };
        let band = BrowBand::new(spec);
        for offset in 0..count {
            let vertex_index = body_base + offset;
            let Some(point) = body_mesh.positions.get(vertex_index).copied() else {
                break;
            };
            let weight = band.weight(point);
            if weight <= 1e-4 {
                continue;
            }
            let slot = &mut weights.per_vertex[vertex_index];
            let mut merged: Vec<(u16, f32)> = slot
                .iter()
                .filter(|influence| influence.weight > 0.0)
                .map(|influence| (influence.bone, influence.weight * (1.0 - weight)))
                .collect();
            merged.push((palette_index, weight));
            write_influences(slot, merged);
        }
    }
}

/// 头壳在 body mesh 里的竖直高度（第一个 body range 就是头壳）。
fn shell_height(body_mesh: &BodyMesh, body_ranges: &[(u32, usize, usize)]) -> f32 {
    let Some((_, count, body_base)) = body_ranges.first() else {
        return 0.0;
    };
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for index in *body_base..(*body_base + count) {
        let Some(point) = body_mesh.positions.get(index) else {
            break;
        };
        min = min.min(point.z);
        max = max.max(point.z);
    }
    (max - min).max(0.0)
}


/// P2-7 指管分区：手部顶点只允许被「自己那根手指的 3 节 + 掌骨」驱动。
///
/// 为什么必须做这一步：通用求解器按最近骨段分配，而五根手指的骨段彼此只隔
/// 4–5mm。平滑两遍之后，食指顶点会分到中指骨的一截权重，握拳时食指被中指
/// 拖走——手看上去像橡皮。分区规则是**排他**的：
/// * 顶点到掌骨段（腕点→中指掌指关节）的距离 ≤ 到最近指骨段的距离 → 只留掌骨
///   （掌心、掌背保持刚性，不会被指根扯动）。
/// * 否则只留**最近那条指链**的 3 节骨 + 掌骨，其它手指的权重全部丢掉。
///
/// 保留的手掌骨权重让指根有过渡带，所以分区边界不会出现硬折。
pub(super) fn apply_hand_weight_rules(
    weights: &mut SkinWeights,
    body_mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
) -> (usize, usize) {
    let mut rebuilt_counts = (0_usize, 0_usize);
    for left in [true, false] {
        let hand_name =
            if left { BoneName::HandL.as_str() } else { BoneName::HandR.as_str() };
        let Some(hand_index) = weights.palette.iter().position(|name| name == hand_name) else {
            continue;
        };
        if skeleton.bone(hand_name).is_none() {
            continue;
        }
        // 5 条指链，每条 3 段（只收本侧）。`finger_bone_segments` 是按
        // 拇指→小指、每指 3 节排好序的，所以每 3 条一组就是一条链。
        let suffix = if left { "_l" } else { "_r" };
        let mut chains: Vec<Vec<u16>> = Vec::with_capacity(5);
        let mut chain_segments: Vec<Vec<(Vec3, Vec3)>> = Vec::with_capacity(5);
        let mut per_chain = 0_usize;
        for (name, _, _) in crate::skeleton::finger_bone_segments() {
            if !name.ends_with(suffix) {
                continue;
            }
            let Some(palette_index) = weights.palette.iter().position(|entry| entry == name) else {
                continue;
            };
            let Some(bone) = skeleton.bone(name) else { continue };
            if per_chain == 0 {
                chains.push(Vec::with_capacity(3));
                chain_segments.push(Vec::with_capacity(3));
            }
            if let Some(chain) = chains.last_mut() {
                chain.push(palette_index as u16);
            }
            if let Some(segments) = chain_segments.last_mut() {
                segments.push((bone.head, bone.tail));
            }
            per_chain = (per_chain + 1) % 3;
        }
        if chains.is_empty() {
            continue;
        }
        // palette 索引 → 指链序号，用来判断「这个顶点属于哪根手指」。
        let bone_to_chain: std::collections::HashMap<u16, usize> = chains
            .iter()
            .enumerate()
            .flat_map(|(chain_index, chain)| {
                chain.iter().map(move |bone| (*bone, chain_index))
            })
            .collect();
        let side_bones: std::collections::HashSet<u16> = chains
            .iter()
            .flat_map(|chain| chain.iter().copied())
            .chain(std::iter::once(hand_index as u16))
            .collect();
        for vertex_index in 0..weights.per_vertex.len() {
            let Some(point) = body_mesh.positions.get(vertex_index).copied() else { break };
            let slot = weights.per_vertex[vertex_index];
            let dominant = slot[0].bone;
            if slot[0].weight <= 1e-6 || !side_bones.contains(&dominant) {
                continue;
            }
            // 每条指链到该顶点的距离（取链上最近的骨段）。
            let mut chain_distance: Vec<f32> = Vec::with_capacity(chain_segments.len());
            let mut nearest: Option<(usize, f32)> = None;
            for (chain_index, segments) in chain_segments.iter().enumerate() {
                let distance = segments
                    .iter()
                    .map(|(head, tail)| point_segment_distance(point, *head, *tail))
                    .fold(f32::INFINITY, f32::min);
                chain_distance.push(distance);
                if nearest.is_none_or(|(_, best)| distance < best) {
                    nearest = Some((chain_index, distance));
                }
            }
            // 允许集分两种，看**现有主导骨**是不是某一根指骨：
            //
            // * 主导骨是某根指骨 → 这个顶点属于那根手指，只允许「掌骨 + 自己那
            //   条链」。邻指骨一根都不放行：指间缝只有 4–5mm，反平方距离会让
            //   食指内侧的顶点吃进中指近节的权重，点指时从食指下沿拉出一片薄
            //   楔（实测图里就是这样）。
            // * 主导骨是掌骨（掌心、掌背、指根织带） → 允许「掌骨 + 全部近节 +
            //   最近那条链」。织带本来就该在相邻两指的近节之间过渡，否则中指
            //   一卷，织带就撕成硬边。
            //
            // 权重是**重建**不是过滤：掌骨段原来伸到指尖，通用求解器把一部分
            // 指节顶点判给了掌骨，过滤会把这些顶点冻在原地，邻点却跟着卷走。
            let dominant_chain = bone_to_chain.get(&dominant).copied();
            let mut allowed: Vec<u16> = Vec::with_capacity(6);
            allowed.push(hand_index as u16);
            match dominant_chain {
                Some(chain_index) => {
                    allowed.extend(chains[chain_index].iter().copied());
                    // 织带（两指之间那片皮）不能只跟一根手指：只跟一根，邻指一卷
                    // 就把织带拉成薄楔。判据是**距离相当**——最近的第二条链在
                    // 1.3 倍距离以内，说明这个顶点夹在两指之间，两条链都放行，
                    // 弯曲时它折在中间而不是被扯开。长在指管表面的顶点离邻链
                    // 有 3 倍以上的距离，进不来。
                    if let Some((_, nearest_distance)) = nearest {
                        let mut ranked: Vec<(usize, f32)> = chain_distance
                            .iter()
                            .copied()
                            .enumerate()
                            .filter(|(index, _)| *index != chain_index)
                            .collect();
                        ranked.sort_by(|left, right| left.1.total_cmp(&right.1));
                        if let Some((other, distance)) = ranked.first().copied() {
                            if distance <= nearest_distance * 2.0 {
                                allowed.extend(chains[other].iter().copied());
                            }
                        }
                    }
                }
                None => {
                    // 掌骨主导的顶点（掌心、掌背、指根织带）**只挂手掌骨**。
                    // 掌心皮肤本来就相对掌骨近乎刚性；按反平方距离硬掺指骨，
                    // 指根外侧那片掌肉会拿到 27% ring_01，握拳时整块掌心被拽
                    // 着挪 1cm（实测）。指节一侧的渐变由「指骨主导」那条分支
                    // 负责，它已经带上了织带双链混合。
                }
            }
            // 正则项必须按**手指尺度**取，不能沿用整身求解器的 `0.01·H`：
            // H=7 时那是 0.07 单位 ≈ 1.7cm，比整根手指半径还大 5 倍，反平方
            // 距离被它压平，中指内侧的顶点会拿到 38% 食指权重（实测拉伸审计
            // 里就是这么暴露的），点指时那一片顶点不走、邻点走，拉出薄楔。
            let epsilon = (0.0005 * skeleton.character_height).max(1e-4);
            let mut merged: Vec<(u16, f32)> = Vec::with_capacity(allowed.len());
            for bone_index in &allowed {
                let Some(name) = weights.palette.get(*bone_index as usize) else { continue };
                let Some(bone) = skeleton.bone(name) else { continue };
                let distance = point_segment_distance(point, bone.head, bone.tail);
                merged.push((*bone_index, 1.0 / (distance + epsilon).powi(2)));
            }
            if merged.is_empty() {
                merged.push((hand_index as u16, 1.0));
            }
            write_influences(&mut weights.per_vertex[vertex_index], merged);
            if left {
                rebuilt_counts.0 += 1;
            } else {
                rebuilt_counts.1 += 1;
            }
        }
    }
    rebuilt_counts
}

fn point_segment_distance(point: Vec3, head: Vec3, tail: Vec3) -> f32 {
    let segment = tail - head;
    let length_squared = segment.length_squared();
    if length_squared <= 1e-12 {
        return point.distance(head);
    }
    let t = ((point - head).dot(segment) / length_squared).clamp(0.0, 1.0);
    (head + segment * t).distance(point)
}

/// 头壳网格（SHA 空间，**按位置焊接后**）。
///
/// 原始索引按 UV/法线拆点，不焊接就找不到真正的眼孔环，也找不到唇缘折点。
/// 主体节点里 y 最高的那块 primitive 就是头壳（GLB 是 Y-up）。
pub(super) fn head_shell_part(parts: &[MeshPart]) -> Option<&MeshPart> {
    parts
        .iter()
        .filter(|part| part.is_body)
        .max_by(|a, b| a.min.y.total_cmp(&b.min.y))
}

pub(super) fn head_shell(parts: &[MeshPart], vertices: &[Vertex], indices: &[u32]) -> Option<WeldedShell> {
    let shell_part = head_shell_part(parts)?;
    let start = shell_part.vertex_start;
    let end = start + shell_part.vertex_count;
    if end > vertices.len() {
        return None;
    }
    let positions: Vec<Vec3> = vertices[start..end]
        .iter()
        .map(|vertex| glb_point_to_sha(Vec3::from_array(vertex.position)))
        .collect();
    let triangles: Vec<[u32; 3]> = indices
        [shell_part.index_start..shell_part.index_start + shell_part.index_count]
        .chunks_exact(3)
        .map(|chunk| [
            chunk[0].saturating_sub(start as u32),
            chunk[1].saturating_sub(start as u32),
            chunk[2].saturating_sub(start as u32),
        ])
        .collect();
    Some(weld(&positions, &triangles))
}

/// 推导 SHA 1.1 的四根面部骨与上睑权重带。
///
/// 眼球与眉部件的包围盒用来定上睑与眉骨的位置；部件类别来自
/// `face::classify`，所以"哪些是眼球、哪些是眉"已经有几何依据，不是按名字猜。
pub(super) fn derive_face_bones(
    shell: Option<&ShellMesh>,
    part_geometry: &[PartGeometry],
    classifications: &[PartClassification],
    brow_meshes: &[Vec<Vec3>],
) -> (Vec<FacialBoneSpec>, Vec<LidBand>) {
    let mut eyes: Vec<ShaBounds> = Vec::new();
    let mut brows: Vec<ShaBounds> = Vec::new();
    for (index, entry) in classifications.iter().enumerate() {
        let geometry = &part_geometry[index];
        let bounds = ShaBounds { min: geometry.min, max: geometry.max };
        match entry.kind {
            PartKind::Eyeball => eyes.push(bounds),
            PartKind::Brow => brows.push(bounds),
            _ => {}
        }
    }
    let _ = glb_bounds_to_sha;
    derive_facial_bones(shell, &eyes, &brows, brow_meshes)
}
