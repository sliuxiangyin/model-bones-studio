//! 分类复核及网格分区。所有比较均在 SHA 空间，+X 为角色左侧。
use super::{PartClassification, PartGeometry, PartKind, name_prior};
use crate::{
    face_bones::glb_point_to_sha,
    landmarks::LandmarkCandidate,
    loader::{MeshPart, Vertex},
    skeleton::DraftSkeleton,
};
use glam::Vec3;

impl PartKind {
    pub fn is_eye(self) -> bool {
        self == Self::Eyeball || self.eye_side().is_some()
    }

    pub fn eye_side(self) -> Option<bool> {
        match self {
            Self::EyeLeft => Some(true),
            Self::EyeRight => Some(false),
            _ => None,
        }
    }
}

impl PartClassification {
    /// UI 与烘焙共用已分配的眼骨。双眼共用或无归属时不猜侧别。
    pub fn resolved_kind(&self) -> PartKind {
        use crate::config::BoneName;
        if self.kind != PartKind::Eyeball {
            return self.kind;
        }
        match self.bone.as_deref().and_then(BoneName::parse) {
            Some(BoneName::EyeL) => PartKind::EyeLeft,
            Some(BoneName::EyeR) => PartKind::EyeRight,
            _ => self.kind,
        }
    }
}

impl PartGeometry {
    pub(crate) fn shared_eyes(&self) -> bool {
        self.center().x.abs() <= self.extent().x * 0.125
    }
}

/// 只有两排且高度差明显时才用相对高度推断；缺一排或重叠不猜。
pub(super) fn resolve_teeth(kinds: &mut [Option<PartKind>], parts: &[PartGeometry]) {
    let rows: Vec<_> = parts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            (kinds[i] == Some(PartKind::Teeth)
                && matches!(
                    name_prior(&p.node),
                    Some(PartKind::Teeth | PartKind::TeethUpper | PartKind::TeethLower)
                ))
            .then_some(i)
        })
        .collect();
    let &[a, b] = rows.as_slice() else { return };
    let delta = parts[a].center().z - parts[b].center().z;
    if delta.abs() <= 0.15 * parts[a].extent().z.max(parts[b].extent().z) {
        return;
    }
    let (upper, lower) = if delta > 0. { (a, b) } else { (b, a) };
    kinds[upper] = Some(PartKind::TeethUpper);
    kinds[lower] = Some(PartKind::TeethLower);
}

/// 先复核再推导枢轴和面部骨，避免把不确定的部件当定位器。
pub(crate) fn refine_bindings(
    parts: &[PartGeometry],
    classes: &mut [PartClassification],
    landmarks: &[LandmarkCandidate],
) {
    let anchor = |id: &str| {
        landmarks
            .iter()
            .find(|p| p.id == id && p.position.is_finite())
            .map(|p| p.position)
    };
    let eyes = anchor("eye_l")
        .zip(anchor("eye_r"))
        .filter(|(l, r)| l.x > r.x);
    let jaw = anchor("jaw");
    let rows = [PartKind::TeethUpper, PartKind::TeethLower].map(|kind| {
        let mut candidates = parts
            .iter()
            .zip(classes.iter())
            .filter(|(_, c)| c.kind == kind);
        let Some((first, _)) = candidates.next() else {
            return (None, false);
        };
        let (mut low, mut high) = (first.min.z, first.max.z);
        for (part, _) in candidates {
            // Loader labels are unique per source node, not per material split.
            if part.node != first.node {
                return (Some(first.center().z), true);
            }
            low = low.min(part.min.z);
            high = high.max(part.max.z);
        }
        (Some((low + high) * 0.5), false)
    });
    let inverted = matches!((rows[0].0,rows[1].0),(Some(upper),Some(lower)) if upper<=lower);
    for (p, c) in parts.iter().zip(classes) {
        let center = p.center();
        if c.kind.is_eye() && p.shared_eyes() {
            let spans = eyes.is_some_and(|(l, r)| {
                let margin = l.distance(r) * 0.35;
                [l, r]
                    .iter()
                    .all(|eye| eye.distance(eye.clamp(p.min, p.max)) <= margin)
                    && p.min.x < (l.x + r.x) * 0.5
                    && p.max.x > (l.x + r.x) * 0.5
            });
            c.confirmed = spans
                && p.triangles > 0
                && (c.manual
                    || (name_prior(&p.node) == Some(PartKind::Eyeball)
                        && p.extent().x > 1.5 * p.extent().z));
            c.confidence = if c.confirmed { 1.0 } else { 0.35 };
            c.note = if c.confirmed {
                "双眼共用网格，按眼部标注分区"
            } else {
                "双眼分区依据不足，待确认"
            }
            .into();
            continue;
        }
        if c.manual || p.triangles == 0 {
            continue;
        }
        // 主体可能是全身，单凭薄片比例会把衣物判为睫毛。仅几何候选
        // 还需落在眼周，允许一片横跨双眼。保留人工指定和明确的睫毛名称。
        if c.kind == PartKind::Lash && name_prior(&p.node) != Some(PartKind::Lash) {
            let near_eye = eyes.is_some_and(|(l, r)| {
                let margin = l.distance(r) * 0.55;
                center.distance(center.clamp(l.min(r), l.max(r))) <= margin
                    && [l, r].iter().any(|eye| eye.distance(eye.clamp(p.min, p.max)) <= margin)
            });
            if !near_eye {
                c.kind = PartKind::Unknown;
                c.confirmed = false;
                c.confidence = 0.20;
                c.note = "缺少眼周位置依据，取消几何睫毛推断".into();
            }
            continue;
        }
        let Some((l, r)) = eyes else { continue };
        let span = l.distance(r);
        let mid = (l + r) * 0.5;
        let valid = match c.kind {
            PartKind::Eyeball => center.distance(if center.x > 0. { l } else { r }) <= span * 0.55,
            PartKind::TeethUpper | PartKind::TeethLower | PartKind::Tongue => {
                let Some(jaw) = jaw else { continue };
                let near = (center.x - mid.x).abs() < span * 0.55
                    && center.z < mid.z
                    && center.z >= jaw.z - span * 0.6
                    && (center.y - jaw.y).abs() < span;
                let teeth = c.kind != PartKind::Tongue;
                if teeth && (rows[usize::from(c.kind == PartKind::TeethLower)].1 || inverted) {
                    c.confirmed = false;
                    c.note = "牙齿候选重复或上下位置冲突，请确认".into();
                    continue;
                }
                // A named upper arch may include the palate. A narrow thickness
                // test is not a reliable veto if the unique pair is in order.
                let paired = teeth && rows.iter().all(|(z, duplicate)| z.is_some() && !duplicate);
                let size = p.extent();
                if near
                    && name_prior(&p.node) == Some(c.kind)
                    && size.x < span * 1.5
                    && size.z < span * if paired { 1.0 } else { 0.65 }
                    && size.y < span * 1.65
                    && c.confidence >= 0.6
                {
                    c.confirmed = true;
                    c.confidence = 0.9;
                    c.note = "名称与口腔位置吻合".into();
                }
                near
            }
            _ => continue,
        };
        if !valid {
            c.confirmed = false;
            c.confidence = 0.35;
            c.note = "部件与标注位置不符，待确认".into();
        }
    }
}

/// 两侧必须都有顶点；单侧解除后另一侧继续用原来的分区，不整块改绑。
pub(crate) fn bind_shared_eyes(
    parts: &[MeshPart],
    classes: &mut [PartClassification],
    vertices: &mut [Vertex],
    skeleton: &DraftSkeleton,
) {
    let joint = |name: &str| {
        skeleton
            .bones
            .iter()
            .enumerate()
            .find(|(_, b)| b.name == name)
            .map(|(i, b)| (i as u32, b.head))
    };
    let pair = joint("eye_l")
        .zip(joint("eye_r"))
        .filter(|((_, l), (_, r))| l.x > r.x);
    for (p, c) in parts.iter().zip(classes) {
        if !c.kind.is_eye() || !c.confirmed || c.bone.is_some() {
            continue;
        }
        let Some(((li, l), (ri, r))) = pair else {
            c.confirmed = false;
            continue;
        };
        let mesh = &mut vertices[p.vertex_start..p.vertex_start + p.vertex_count];
        let left = |v: &Vertex| {
            let pos = glb_point_to_sha(Vec3::from_array(v.position));
            pos.distance_squared(l) < pos.distance_squared(r)
        };
        if !mesh.iter().any(left) || mesh.iter().all(left) {
            c.confirmed = false;
            c.note = "眼球网格缺少一侧顶点，待确认".into();
            continue;
        }
        for v in mesh {
            let side = left(v);
            if c.kind.eye_side().is_some_and(|selected| selected != side) {
                continue;
            }
            v.joints = [if side { li } else { ri }; 4];
            v.weights = [1., 0., 0., 0.];
        }
    }
}

/// 更换主体后按原始 primitive 顺序重建求解输入，保留所有场景网格及 GPU 索引。
pub(crate) fn apply_body_selection(
    parts: &mut [MeshPart],
    classes: &[PartClassification],
    vertices: &[Vertex],
    indices: &[u32],
    points: &mut Vec<Vec3>,
    triangles: &mut Vec<[u32; 3]>,
    ranges: &mut Vec<(u32, usize, usize)>,
) -> anyhow::Result<()> {
    let selected = |c: &PartClassification| c.confirmed && c.kind == PartKind::Body;
    if parts
        .iter()
        .zip(classes)
        .all(|(p, c)| p.is_body == selected(c))
    {
        return Ok(());
    }
    anyhow::ensure!(classes.iter().any(selected), "请至少保留一个主体网格");
    points.clear();
    triangles.clear();
    ranges.clear();
    for (p, c) in parts.iter_mut().zip(classes) {
        p.is_body = selected(c);
        if !p.is_body {
            continue;
        }
        let base = points.len();
        ranges.push((p.vertex_start as u32, p.vertex_count, base));
        points.extend(
            vertices[p.vertex_start..p.vertex_start + p.vertex_count]
                .iter()
                .map(|v| glb_point_to_sha(Vec3::from_array(v.position))),
        );
        for tri in indices[p.index_start..p.index_start + p.index_count].chunks_exact(3) {
            let mut local = [0; 3];
            for (dst, &idx) in local.iter_mut().zip(tri) {
                let offset = (idx as usize).wrapping_sub(p.vertex_start);
                anyhow::ensure!(offset < p.vertex_count, "主体 {} 三角面索引越界", p.node);
                *dst = (base + offset) as u32;
            }
            triangles.push(local);
        }
    }
    Ok(())
}
