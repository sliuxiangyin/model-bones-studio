//! 口腔部件（上下牙、舌头）的几何提取。
//!
//! 牙齿与舌头是**独立图元**，不在头壳里，所以头壳的形态键 CSR 不会覆盖到它们。
//! 这里把它们的 GPU 顶点区间与静止几何取出来，供两处使用：
//!
//! * **FaceIt 参考求值**：把同一份几何送进 FaceIt，建 `faceit_upper_teeth` /
//!   `faceit_lower_teeth` / `faceit_tongue` 顶点组，拿到牙舌的真实位移。
//!   FaceIt 没有这些顶点组时会把对应骨整组删掉，参考侧就没有牙舌数据。
//! * **运行时联动**：下牙与舌头按颌骨的刚体变换跟随嘴部形态键。
//!
//! 静止位置用 SHA 空间（`glb_point_to_sha`），与 FaceIt 参考求值、形态键 delta
//! 完全同一空间——着色器里 `scene_to_sha(position) + delta` 的 delta 就是这个空间的量。

use crate::face::bones::glb_point_to_sha;
use crate::face::parts::PartKind;
use crate::loader::{LoadedCharacter, MeshPart};
use glam::Vec3;

/// 口腔部件的类别。与 `PartKind` 的牙/舌分类一一对应。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MouthKind {
    TeethUpper,
    TeethLower,
    Tongue,
}

impl MouthKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::TeethUpper => "teeth-upper",
            Self::TeethLower => "teeth-lower",
            Self::Tongue => "tongue",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Some(match label {
            "teeth-upper" => Self::TeethUpper,
            "teeth-lower" => Self::TeethLower,
            "tongue" => Self::Tongue,
            _ => return None,
        })
    }

    /// FaceIt 认牙/舌的顶点组名。参考脚本必须用同名，否则 FaceIt 不建对应骨。
    pub fn faceit_group(self) -> &'static str {
        match self {
            Self::TeethUpper => "faceit_upper_teeth",
            Self::TeethLower => "faceit_lower_teeth",
            Self::Tongue => "faceit_tongue",
        }
    }

    fn of(kind: PartKind) -> Option<Self> {
        match kind {
            PartKind::TeethUpper => Some(Self::TeethUpper),
            PartKind::TeethLower => Some(Self::TeethLower),
            PartKind::Tongue => Some(Self::Tongue),
            _ => None,
        }
    }
}

/// 一个口腔部件在共享顶点缓冲里的落点与静止几何。
#[derive(Clone, Debug)]
pub struct MouthPart {
    pub kind: MouthKind,
    pub node: String,
    pub primitive: usize,
    /// 在共享顶点缓冲里的起点。
    pub gpu_base: usize,
    pub vertex_count: usize,
    /// SHA 空间静止位置，与 GPU 顶点一一对应。
    pub positions: Vec<Vec3>,
    /// 局部索引三角形。
    pub triangles: Vec<[u32; 3]>,
}

impl MouthPart {
    pub fn end(&self) -> usize {
        self.gpu_base + self.vertex_count
    }

    /// 该部件在 GPU 顶点缓冲里的第 `index` 个顶点（SHA 空间静止位置）。
    pub fn position(&self, index: usize) -> Option<Vec3> {
        self.positions.get(index).copied()
    }
}

// Same nearest-side assignment as bind_shared_eyes. Landmarks only select
// a group, never the rotation center. Preserve the primitive's vertex order.
pub(super) fn eye_sides(model: &LoadedCharacter, kind: PartKind, points: &[Vec3]) -> Vec<bool> {
    if let Some(left) = kind.eye_side() {
        return vec![left; points.len()];
    }
    if kind != PartKind::Eyeball {
        return Vec::new();
    }
    use crate::config::BoneName;
    let anchor = |name: BoneName| {
        model
            .landmarks
            .iter()
            .find(|p| p.id == name.as_str())
            .map(|p| p.position)
    };
    let Some((l, r)) = anchor(BoneName::EyeL)
        .zip(anchor(BoneName::EyeR))
        .filter(|(l, r)| l.x > r.x)
    else {
        return Vec::new();
    };
    points
        .iter()
        .map(|p| p.distance_squared(l) < p.distance_squared(r))
        .collect()
}

// FaceIt pivot_manager.get_eye_pivot_from_vertex_group: first max/min Z,
// then numpy.mean over the two complete world-space positions.
fn eye_group_pivot(points: &[Vec3]) -> Option<Vec3> {
    let mut hi = *points.first()?;
    let mut lo = hi;
    for &p in points {
        if p.z > hi.z {
            hi = p;
        }
        if p.z < lo.z {
            lo = p;
        }
    }
    Some(((hi.as_dvec3() + lo.as_dvec3()) * 0.5).as_vec3())
}

/// Use the resolved Studio part assignments for both rig fitting and reference capture.
pub fn build_faceit_locators(loaded: &LoadedCharacter) -> crate::face::rig_fit::LocatorInputs {
    if !loaded.face_options.regions.is_empty()
        && let Some((view, _)) = super::face_regions::split(loaded)
    {
        return build_faceit_locators(&view);
    }
    let mut locators = crate::face::rig_fit::LocatorInputs::default();
    let mut groups = [Vec::new(), Vec::new()];
    for c in &loaded.classifications {
        let kind = c.resolved_kind();
        if !kind.is_eye() {
            continue;
        }
        let Some(part) = loaded
            .parts
            .iter()
            .find(|p| p.node == c.node && p.primitive == c.primitive)
        else {
            continue;
        };
        let points: Vec<_> = positions(part, loaded).collect();
        for (point, left) in points.iter().zip(eye_sides(loaded, kind, &points)) {
            groups[usize::from(!left)].push(*point);
        }
    }
    let options = &loaded.face_options;
    locators.jaw_pivot = options.jaw_pivot.map(Vec3::from);
    locators.upper_locator = options.upper_locator.map(Vec3::from);
    locators.lower_locator = options.lower_locator.map(Vec3::from);
    let eyes = groups.each_ref().map(|v| eye_group_pivot(v));
    [locators.eye_pivot_l, locators.eye_pivot_r] = options.manual_eyes.map_or_else(
        || eyes,
        |eyes| eyes.map(|p| Some(Vec3::from(p))),
    );
    for (kind, part) in assigned_parts(loaded) {
        let target = match kind {
            MouthKind::TeethUpper => &mut locators.upper_teeth,
            MouthKind::TeethLower => &mut locators.lower_teeth,
            MouthKind::Tongue => &mut locators.tongue,
        };
        if part.vertex_count > 0 {
            target
                .get_or_insert_with(Vec::new)
                .extend(positions(part, loaded));
        }
    }
    let [upper, lower] = locators.teeth_centers();
    locators.automatic_centers = [eyes[0], eyes[1], upper, lower];
    locators
}

fn assigned_parts(loaded: &LoadedCharacter) -> impl Iterator<Item = (MouthKind, &MeshPart)> {
    loaded.classifications.iter().filter_map(|entry| {
        let kind = MouthKind::of(entry.kind)?;
        let part = loaded
            .parts
            .iter()
            .find(|p| p.node == entry.node && p.primitive == entry.primitive)?;
        let end = part.vertex_start.checked_add(part.vertex_count)?;
        (end <= loaded.vertices.len()).then_some((kind, part))
    })
}

pub(super) fn positions<'a>(
    part: &MeshPart,
    loaded: &'a LoadedCharacter,
) -> impl Iterator<Item = Vec3> + 'a {
    loaded.vertices[part.vertex_start..part.vertex_start + part.vertex_count]
        .iter()
        .map(|vertex| glb_point_to_sha(Vec3::from_array(vertex.position)))
}

/// 按部件分类取出牙与舌头。
///
/// 只认已经分出上下牙的分类：`PartKind::Teeth`（分不出高低）不猜——FaceIt 那边
/// 也是按上/下两张嘴分别绑定的，混成一块就没法复刻它的联动语义。
pub fn mouth_parts(loaded: &LoadedCharacter) -> Vec<MouthPart> {
    let mut out = Vec::new();
    for (kind, part) in assigned_parts(loaded) {
        if let Some(found) = build(kind, part, loaded) {
            out.push(found);
        }
    }
    out.sort_by_key(|part| part.kind);
    out
}

fn build(kind: MouthKind, part: &MeshPart, loaded: &LoadedCharacter) -> Option<MouthPart> {
    let positions = positions(part, loaded).collect();
    let triangles = local_triangles(part, loaded)?; // Primitive-local indices, never GPU offsets.
    Some(MouthPart {
        kind,
        node: part.node.clone(),
        primitive: part.primitive,
        gpu_base: part.vertex_start,
        vertex_count: part.vertex_count,
        positions,
        triangles,
    })
}

pub(super) fn local_triangles(part: &MeshPart, loaded: &LoadedCharacter) -> Option<Vec<[u32; 3]>> {
    let indices = loaded
        .indices
        .get(part.index_start..part.index_start.checked_add(part.index_count)?)?;
    primitive_triangles(indices, part.vertex_start, part.vertex_count)
}

fn primitive_triangles(indices: &[u32], base: usize, count: usize) -> Option<Vec<[u32; 3]>> {
    let end = base.checked_add(count)?;
    if indices.is_empty() || indices.len() % 3 != 0 {
        return None;
    }
    indices
        .chunks_exact(3)
        .map(|tri| {
            let mut local = [0u32; 3];
            for (slot, value) in local.iter_mut().zip(tri) {
                let index = *value as usize;
                if index < base || index >= end {
                    return None;
                }
                *slot = (index - base) as u32;
            }
            Some(local)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_indices_reject_partial_or_foreign_faces() {
        assert_eq!(primitive_triangles(&[7, 9, 8], 7, 3), Some(vec![[0, 2, 1]]));
        for indices in [&[7, 8, 9, 7, 8, 10][..], &[6, 7, 8], &[7, 8, 9, 7], &[]] {
            assert!(primitive_triangles(indices, 7, 3).is_none());
        }
    }

    #[test]
    fn mouth_kind_labels_round_trip() {
        for kind in [
            MouthKind::TeethUpper,
            MouthKind::TeethLower,
            MouthKind::Tongue,
        ] {
            assert_eq!(MouthKind::from_label(kind.label()), Some(kind));
            assert!(kind.faceit_group().starts_with("faceit_"));
        }
        assert_eq!(MouthKind::from_label("teeth"), None);
        assert_eq!(MouthKind::from_label("body"), None);
    }

    /// 未分出上下的牙不算口腔部件：FaceIt 那边也是分开两张嘴绑的。
    #[test]
    fn unresolved_teeth_are_not_mouth_parts() {
        assert_eq!(MouthKind::of(PartKind::Teeth), None);
        assert_eq!(MouthKind::of(PartKind::Body), None);
        assert_eq!(
            MouthKind::of(PartKind::TeethLower),
            Some(MouthKind::TeethLower)
        );
        assert_eq!(MouthKind::of(PartKind::Tongue), Some(MouthKind::Tongue));
    }
}
