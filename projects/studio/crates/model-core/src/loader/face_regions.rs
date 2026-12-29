//! FaceIt split_by_faceit_groups 的临时几何。顶点重排只在绑定副本上生效。
use super::{FaceOptions, FaceRegion, LoadedCharacter, MeshPart, PartKind};
use crate::face::morph::MorphRuntime;
use glam::Vec3;
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Default)]
pub struct PickMesh {
    parts: Vec<MeshPart>,
    positions: Vec<Vec3>,
    indices: Vec<u32>,
}
impl PickMesh {
    pub(super) fn new(m: &LoadedCharacter) -> Self {
        Self {
            parts: m.parts.clone(),
            positions: m
                .vertices
                .iter()
                .map(|v| {
                    let [x, z, y] = v.position;
                    Vec3::new(x, -y, z)
                })
                .collect(),
            indices: m.indices.clone(),
        }
    }
    pub fn remaining(&self, options: &FaceOptions, node: usize, kind: PartKind) -> Vec<FaceRegion> {
        self.parts
            .iter()
            .filter(|p| p.source_node == node)
            .filter_map(|p| {
                let mut used = vec![false; p.vertex_count];
                for r in options
                    .regions
                    .iter()
                    .filter(|r| r.node == node && r.primitive == p.primitive)
                {
                    for &i in &r.vertices {
                        *used.get_mut(i as usize)? = true;
                    }
                }
                let vertices: Vec<_> = used
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, taken)| (!taken).then_some(i as u32))
                    .collect();
                (!vertices.is_empty()).then(|| FaceRegion {
                    node,
                    primitive: p.primitive,
                    kind: kind.label().into(),
                    vertices,
                })
            })
            .collect()
    }
    pub fn hit(
        &self,
        hidden: &HashSet<String>,
        mut intersect: impl FnMut([Vec3; 3]) -> Option<(f32, usize)>,
        mode: usize,
        kind: PartKind,
    ) -> Option<FaceRegion> {
        let mut best = None;
        let mut depth = f32::INFINITY;
        for p in &self.parts {
            if hidden.contains(&p.node) {
                continue;
            }
            for t in self
                .indices
                .get(p.index_start..p.index_start + p.index_count)?
                .chunks_exact(3)
            {
                let ids = [t[0], t[1], t[2]];
                if let Some((d, i)) = intersect(ids.map(|v| self.positions[v as usize]))
                    && d < depth
                {
                    depth = d;
                    best = Some((p, ids, i));
                }
            }
        }
        let (p, ids, i) = best?;
        let base = p.vertex_start as u32;
        let vertices = match mode {
            1 => vec![],
            2 => component(
                &self.indices[p.index_start..p.index_start + p.index_count],
                base,
                p.vertex_count,
                ids[i] - base,
            ),
            3 => ids.map(|v| v - base).to_vec(),
            _ => vec![ids[i] - base],
        };
        Some(FaceRegion {
            node: p.source_node,
            primitive: p.primitive,
            kind: kind.label().into(),
            vertices,
        })
    }
}
fn component(indices: &[u32], base: u32, n: usize, seed: u32) -> Vec<u32> {
    let mut adj = vec![Vec::new(); n];
    for t in indices.chunks_exact(3) {
        for &a in t {
            adj[(a - base) as usize].extend(t.iter().map(|&x| x - base));
        }
    }
    let mut seen = vec![false; n];
    let mut stack = vec![seed];
    while let Some(v) = stack.pop() {
        if !std::mem::replace(&mut seen[v as usize], true) {
            stack.extend(&adj[v as usize]);
        }
    }
    seen.iter()
        .enumerate()
        .filter_map(|(i, &yes)| yes.then_some(i as u32))
        .collect()
}
impl FaceOptions {
    pub fn assign(&mut self, mut selection: FaceRegion) {
        let ids: HashSet<_> = selection.vertices.iter().copied().collect();
        for r in &mut self.regions {
            if r.node == selection.node && r.primitive == selection.primitive {
                if r.kind == selection.kind {
                    selection.vertices.extend_from_slice(&r.vertices);
                    r.vertices.clear()
                } else {
                    r.vertices.retain(|i| !ids.contains(i))
                }
            }
        }
        self.regions.retain(|r| !r.vertices.is_empty());
        selection.vertices.sort_unstable();
        selection.vertices.dedup();
        self.regions.push(selection);
    }
}
// Only split temporary copies. Original part ranges and weights stay intact.
pub(super) fn split(m: &LoadedCharacter) -> Option<(LoadedCharacter, Vec<u32>)> {
    let mut copy = m.clone();
    copy.face_options.regions.clear();
    copy.parts.clear();
    copy.classifications.clear();
    copy.indices.clear();
    let mut order: Vec<_> = (0..u32::try_from(m.vertices.len()).ok()?).collect();
    let mut next = m.parts.iter().map(|p| p.primitive).max()?.checked_add(1)?;
    let mut found = 0;
    for p in &m.parts {
        let c = m
            .classifications
            .iter()
            .find(|c| c.node == p.node && c.primitive == p.primitive)?;
        let mut labels = vec![c.resolved_kind().label(); p.vertex_count];
        for r in m
            .face_options
            .regions
            .iter()
            .filter(|r| r.node == p.source_node && r.primitive == p.primitive)
        {
            found += 1;
            let k = PartKind::from_label(&r.kind)?;
            for &v in &r.vertices {
                *labels.get_mut(v as usize)? = k.label()
            }
        }
        if c.resolved_kind() == PartKind::Eyeball
            && labels.iter().any(|v| *v != PartKind::Eyeball.label())
        {
            let points: Vec<_> = super::mouth::positions(p, m).collect();
            for (label, left) in
                labels
                    .iter_mut()
                    .zip(super::mouth::eye_sides(m, PartKind::Eyeball, &points))
            {
                if *label == PartKind::Eyeball.label() {
                    *label = if left {
                        PartKind::EyeLeft
                    } else {
                        PartKind::EyeRight
                    }
                    .label();
                }
            }
        }
        let mut groups = BTreeMap::new();
        for (i, label) in labels.iter().enumerate() {
            groups.entry(*label).or_insert_with(Vec::new).push(i)
        }
        let mut start = p.vertex_start;
        let mut local = vec![0u32; p.vertex_count];
        for (label, ids) in groups {
            let mut part = p.clone();
            let mut class = c.clone();
            class.kind = PartKind::from_label(label)?;
            if class.kind != c.resolved_kind() {
                part.primitive = next;
                next += 1;
                class.primitive = part.primitive;
                class.bone = None;
                class.manual = true;
                class.confirmed = true;
            }
            part.is_body = class.kind == PartKind::Body;
            part.vertex_start = start;
            part.vertex_count = ids.len();
            part.index_start = copy.indices.len();
            for i in ids {
                order[start] = (p.vertex_start + i) as u32;
                copy.vertices[start] = m.vertices[p.vertex_start + i].clone();
                local[i] = start as u32;
                start += 1;
            }
            for tri in m
                .indices
                .get(p.index_start..p.index_start + p.index_count)?
                .chunks_exact(3)
            {
                let t = [tri[0], tri[1], tri[2]].map(|x| x as usize - p.vertex_start);
                if t.iter().all(|&i| labels[i] == label) {
                    copy.indices.extend(t.map(|i| local[i]));
                }
            }
            part.index_count = copy.indices.len() - part.index_start;
            copy.parts.push(part);
            copy.classifications.push(class);
        }
    }
    (found == m.face_options.regions.len()).then_some((copy, order))
}
pub(super) fn scatter(mut rt: MorphRuntime, order: &[u32]) -> MorphRuntime {
    if order.is_empty() {
        return rt;
    }
    let mut inverse = vec![0; order.len()];
    for (i, &v) in order.iter().enumerate() {
        inverse[v as usize] = i;
    }
    let mut offsets = vec![0];
    let mut entries = Vec::with_capacity(rt.entries.len());
    for i in inverse {
        entries.extend_from_slice(&rt.entries[rt.offsets[i] as usize..rt.offsets[i + 1] as usize]);
        offsets.push(entries.len() as u32);
    }
    rt.entries = entries;
    rt.offsets = offsets;
    rt
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires an isolated project copy"]
    fn face_options_reopen() -> anyhow::Result<()> {
        use super::super::{MeshLayout, load_glb, write_face_parts};
        let dir = std::path::PathBuf::from(std::env::var("FACEIT_TEST_PROJECT")?).canonicalize()?;
        let work = std::path::PathBuf::from(std::env::var("MODEL_BONES_STUDIO_WORKDIR")?)
            .canonicalize()?;
        anyhow::ensure!(work.starts_with(&dir) && dir.ends_with("face-groups-check"));
        let model = dir.join("workspace/characters/nren-12_preview.glb");
        let m = load_glb(&model)?;
        let c = m
            .classifications
            .iter()
            .find(|c| c.kind == PartKind::Lash)
            .unwrap();
        let p = m
            .parts
            .iter()
            .find(|p| p.node == c.node && p.primitive == c.primitive)
            .unwrap();
        let o = FaceOptions {
            jaw_pivot: Some([0., -0.03, 1.51]),
            upper_locator: Some([0., -0.09, 1.48]),
            lower_locator: Some([0., -0.09, 1.46]),
            manual_eyes: Some([[0.03, -0.06, 1.55], [-0.03, -0.06, 1.55]]),
            jaw_enhanced: true,
            neck_anchor: Some([0., -0.04, 1.4]),
            auto_weights: true,
            eyes: MeshLayout::Separate,
            teeth: MeshLayout::Auto,
            regions: vec![FaceRegion {
                node: p.source_node,
                primitive: p.primitive,
                kind: "rigid".into(),
                vertices: vec![0, 1, 2],
            }],
        };
        write_face_parts(
            &model,
            &m.part_signature,
            &[(c.node.clone(), c.primitive, PartKind::Lash)],
            &o,
        )?;
        let loaded = load_glb(&model)?;
        assert_eq!(loaded.face_options, o);
        assert!(
            loaded
                .classifications
                .iter()
                .any(|v| v.manual && v.kind == PartKind::Lash)
        );
        let (view, _) = split(&loaded).unwrap();
        assert!(
            view.classifications
                .iter()
                .any(|v| v.kind == PartKind::Rigid)
        );
        Ok(())
    }
    #[test]
    fn disconnected() {
        assert_eq!(component(&[7, 9, 11, 8, 10, 12], 7, 6, 2), [0, 2, 4]);
    }
    #[test]
    fn regions_override() {
        let mut o = FaceOptions::default();
        let mut r = FaceRegion {
            node: 1,
            primitive: 0,
            kind: "lash".into(),
            vertices: vec![1, 2, 3],
        };
        o.assign(r.clone());
        r.kind = "rigid".into();
        r.vertices = vec![2];
        o.assign(r);
        assert_eq!(o.regions[0].vertices, [1, 3]);
        assert_eq!(
            serde_json::from_slice::<FaceOptions>(&serde_json::to_vec(&o).unwrap()).unwrap(),
            o
        );
    }
    #[test]
    fn restore_vertex_order() {
        let m = MorphRuntime {
            names: vec!["a".into()],
            offsets: vec![0, 1, 1, 2],
            entries: vec![[1.; 4], [2.; 4]],
            max_entries_per_vertex: 1,
            touched_vertices: 2,
        };
        let m = scatter(m, &[2, 0, 1]);
        assert_eq!(m.offsets, [0, 0, 1, 2]);
        assert_eq!(m.entries, [[2.; 4], [1.; 4]]);
    }
}
