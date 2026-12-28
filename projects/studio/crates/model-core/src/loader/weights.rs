//! Face and hand weight rules applied after the generic solver.

use super::*;

/// 下牙部件的几何（口裂分区靠它定标）。
///
/// 这里**不看**确认状态：口裂分区是几何测量，不是权重归属，未确认的部件照样
/// 可以拿来量唇缘。面部权重规则走 [`confirmed_lower_teeth_geometry`]。
pub(super) fn lower_teeth_geometry<'a>(
    part_geometry: &'a [PartGeometry],
    classifications: &[PartClassification],
) -> Option<&'a PartGeometry> {
    classifications
        .iter()
        .position(|entry| entry.kind == PartKind::TeethLower)
        .map(|index| &part_geometry[index])
}

/// 只认**已确认**的下牙部件：未确认的部件不驱动面部权重规则。
///
/// 面部规则会把头壳顶点重新判给 `jaw` / `head`，等于拿部件类别当结论用——分类
/// 不可靠时不该这么做。确认类别后重载，规则才重新生效。
pub(super) fn confirmed_lower_teeth_geometry<'a>(
    part_geometry: &'a [PartGeometry],
    classifications: &[PartClassification],
) -> Option<&'a PartGeometry> {
    classifications
        .iter()
        .position(|entry| entry.kind == PartKind::TeethLower && entry.confirmed)
        .map(|index| &part_geometry[index])
}

/// 面部前方阈值：下牙包围盒向前延伸进深的 1.2 倍处（口腔后方归颅骨）。
pub(super) fn face_front_limit(min_y: f32, max_y: f32) -> f32 {
    min_y + (max_y - min_y) * 1.2
}

/// 下颌影响域闸门：把通用求解器撒到全身的下颌权重收回到下颌骨自己的地盘。
///
/// 通用求解器把每根变形骨当成**一条线段**做最近距离衰减。下颌的骨段是
/// 髁突（耳前）→ 下巴，这一段穿过颅骨内部；而 `head` 骨从颅底向前上方长，
/// 根本不覆盖后脑勺。于是后脑勺的顶点离下颌线段比离 `head` 线段更近，
/// 整个后脑勺、耳后、颈后都被判给 `jaw`：实测头壳 21720 个顶点里 12880 个
/// 被 `jaw` 主导（59%），上胸口另有 447 个顶点带 0.18–0.20 的下颌权重。
///
/// 闸门用三条**几何**边界收权（边界跟着角色缩放，不含写死的比例）：
/// * 深度后界 = 髁突平面：髁突之后是颅骨、耳、颈后。
/// * 高度下界 = 下巴骨点：下巴以下是颈、喉、胸口。
/// * 高度上界 = 口裂缝线：缝以上是上颌（脸颊、额头、后脑勺）。
///
/// 收走的下颌权重由 [`write_influences`] 重新归一化摊回该顶点剩下的骨；
/// 顶点只剩一根骨时改判给 `head`（那一带本来就属于颅骨）。
///
/// 边界写进 [`SkinWeights::jaw_region`]，检查器按同一组边界复核——闸门与
/// 检查共用一套数，不会各说各话。
pub(super) fn apply_jaw_region_gate(
    weights: &mut SkinWeights,
    body_mesh: &BodyMesh,
    skeleton: &DraftSkeleton,
    sheet: Option<&MouthSheet>,
) {
    let Some(jaw_index) = weights
        .palette
        .iter()
        .position(|name| name == BoneName::Jaw.as_str())
    else {
        return;
    };
    let Some(jaw_bone) = skeleton.bone(BoneName::Jaw.as_str()) else {
        return;
    };
    #[cfg(test)]
    super::jaw_tests::trace_jaw("before gate", weights);
    let condyle = jaw_bone.head;
    let chin = jaw_bone.tail;
    // 过渡带宽度按角色身高定标：跟着角色一起缩放，不写死绝对长度。
    let band = (skeleton.character_height * 0.007).max(1e-3);
    // 口裂缝线高度取缝两端的中点（两侧唇缘几乎齐平，实测差 0.003）。
    let mouth_line_z = sheet.map(|sheet| {
        let (left, right) = sheet.gap_ends();
        (left.z + right.z) * 0.5
    });
    let head_index = weights
        .palette
        .iter()
        .position(|name| name == BoneName::Head.as_str())
        .unwrap_or(0);
    let mut gated = 0_usize;
    for vertex_index in 0..weights.per_vertex.len() {
        let Some(point) = body_mesh.positions.get(vertex_index).copied() else {
            continue;
        };
        let slot = weights.per_vertex[vertex_index];
        let jaw_weight: f32 = slot
            .iter()
            .filter(|influence| influence.bone as usize == jaw_index)
            .map(|influence| influence.weight)
            .sum();
        if jaw_weight <= 1e-6 {
            continue;
        }
        // 上界：口裂缝线以下才算下颌（脸颊 / 额头 / 后脑勺都在缝以上）。
        let below_seam = sheet.map_or(1.0, |sheet| sheet.jaw_side(point));
        // 后界：髁突平面之前才算下颌。
        let in_front = 1.0 - smoothstep(condyle.y - band, condyle.y + band, point.y);
        // 下界：下巴骨点之上才算下颌。
        let above_chin = smoothstep(chin.z - band, chin.z + band, point.z);
        let seam_height = mouth_line_z.map_or(1.0, |line| {
            1.0 - smoothstep(line - band, line + band, point.z)
        });
        let mask = below_seam * in_front * above_chin * seam_height;
        if mask >= 1.0 - 1e-4 {
            continue;
        }
        let mut merged: Vec<(u16, f32)> = Vec::with_capacity(5);
        for influence in slot.iter() {
            if influence.bone as usize == jaw_index {
                merged.push((influence.bone, influence.weight * mask));
            } else if influence.weight > 0.0 {
                merged.push((influence.bone, influence.weight));
            }
        }
        if merged.iter().all(|(_, weight)| *weight <= 0.0) {
            // 这个顶点原本只有下颌一根骨：判给颅骨（那一带本来就属于颅骨）。
            merged.push((head_index as u16, 1.0));
        }
        write_influences(&mut weights.per_vertex[vertex_index], merged);
        gated += 1;
    }
    #[cfg(test)]
    super::jaw_tests::trace_jaw("after gate", weights);
    weights.jaw_region = Some(JawRegion {
        condyle,
        chin,
        mouth_line_z,
        band,
        gated,
    });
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
    head_floor: Option<f32>,
) {
    // 未确认的下牙部件不驱动这条规则：拿不准的类别不该决定哪些顶点跟下巴走。
    let Some(lower) = confirmed_lower_teeth_geometry(part_geometry, classifications) else {
        return;
    };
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
    // 头身合并的模型按头部算头高——按全身算会把过渡带放大到半个身子。
    let head_height = match head_floor {
        Some(floor) => {
            let top = body_mesh
                .positions
                .iter()
                .map(|point| point.z)
                .fold(f32::NEG_INFINITY, f32::max);
            (top - floor).max(1e-4)
        }
        None => shell_height(body_mesh, body_ranges).max(1e-4),
    };
    let fallback_blend = (head_height * 0.20).max(0.02);

    let Some((_, count, body_base)) = body_ranges.first() else {
        return;
    };
    for vertex_index in *body_base..(*body_base + count) {
        if vertex_index >= body_mesh.positions.len() {
            break;
        }
        let point = body_mesh.positions[vertex_index];
        // 头身合并的模型：颈部以下不是脸，规则不碰。
        if head_floor.is_some_and(|floor| point.z < floor) {
            continue;
        }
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
pub(super) fn write_influences(
    slot: &mut [crate::skinning::Influence; 4],
    merged: Vec<(u16, f32)>,
) {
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
                *influence = crate::skinning::Influence {
                    bone: *bone,
                    weight: *weight / sum,
                };
            }
            None => {
                *influence = crate::skinning::Influence {
                    bone: 0,
                    weight: 0.0,
                }
            }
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
    let Some(head_index) = weights
        .palette
        .iter()
        .position(|name| name == BoneName::Head.as_str())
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

/// 头部区域的下界（SHA z）。只有头身合并成一张网格的模型才需要它。
///
/// 独立头壳存在时，`body_ranges.first()` 本身就是头壳，面部规则的作用域已经
/// 正确。导出的模型常把头和身体并成一个 primitive（role-1 的 `HG_Body`），
/// 这时"头壳"就是整具身体：不圈出头部的话，规则会把全身前表面都判给 jaw
/// （实测 26575 个顶点里 7499 个被 jaw 主导，其中 5467 个在下巴以下）。
///
/// 合并网格用 body 标注里的 `neck` 点定界——它是检测值（MediaPipe）或人工拖
/// 过的点，不是比例估算。拿不到 neck 点就返回 `None`，规则退回原行为。
pub(super) fn head_region_floor(
    shell_part: Option<&MeshPart>,
    body_mesh: &BodyMesh,
    landmarks: &[LandmarkCandidate],
) -> Option<f32> {
    let part = shell_part?;
    // 头壳部件自己的竖直跨度（GLB 是 Y-up）与整具身体比较。
    let part_span = part.max.y - part.min.y;
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for point in &body_mesh.positions {
        min = min.min(point.z);
        max = max.max(point.z);
    }
    let body_span = (max - min).max(1e-6);
    // 头壳不到身高的一半：它是独立的头部网格，作用域已经对了。
    if part_span < body_span * 0.5 {
        return None;
    }
    let neck = landmarks.iter().find(|item| item.id == "neck")?;
    Some(neck.position.z)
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

mod hand;
pub(super) use hand::apply_hand_weight_rules;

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

pub(super) fn head_shell(
    parts: &[MeshPart],
    vertices: &[Vertex],
    indices: &[u32],
) -> Option<WeldedShell> {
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
        .map(|chunk| {
            [
                chunk[0].saturating_sub(start as u32),
                chunk[1].saturating_sub(start as u32),
                chunk[2].saturating_sub(start as u32),
            ]
        })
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
        // 未确认的部件不加骨：分类不可靠时宁可不加，也不拿猜出来的类别去推导
        // 上睑骨与眉骨——错的眼睑骨比没有更糟。用户确认类别后重载才补上。
        if !entry.confirmed {
            continue;
        }
        let geometry = &part_geometry[index];
        let bounds = ShaBounds {
            min: geometry.min,
            max: geometry.max,
        };
        match entry.kind {
            kind if kind.is_eye() && geometry.shared_eyes() => {
                for left in [true, false] {
                    if kind.eye_side().is_some_and(|side| side != left) {
                        continue;
                    }
                    let mut half = ShaBounds {
                        min: geometry.min,
                        max: geometry.max,
                    };
                    if left {
                        half.min.x = geometry.center().x;
                    } else {
                        half.max.x = geometry.center().x;
                    }
                    eyes.push(half);
                }
            }
            kind if kind.is_eye() => eyes.push(bounds),
            PartKind::Brow => brows.push(bounds),
            _ => {}
        }
    }
    let _ = glb_bounds_to_sha;
    derive_facial_bones(shell, &eyes, &brows, brow_meshes)
}
