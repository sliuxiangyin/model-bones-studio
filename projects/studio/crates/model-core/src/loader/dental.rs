//! Resolve exporter-provided dental arch spans into primitive-local FaceIt groups.
use super::{FaceOptions, FaceRegion, MeshLayout, MeshPart, PartClassification, PartKind, Vertex};
use glam::Vec3;
use serde::Deserialize;
use std::ops::Range;

#[derive(Deserialize)]
struct Extras {
    dental: Dental,
}
#[derive(Deserialize)]
struct Dental {
    arches: [Arch; 2],
}
#[derive(Deserialize, Clone, Copy)]
struct Arch {
    start: usize,
    gums: usize,
    wall: usize,
    end: usize,
}

pub(super) fn resolve(
    mut options: FaceOptions,
    doc: &gltf::Document,
    parts: &[MeshPart],
    classes: &[PartClassification],
    vertices: &[Vertex],
    indices: &[u32],
) -> FaceOptions {
    if options.teeth == MeshLayout::Separate {
        return options;
    }
    for p in parts {
        if p.is_body
            || options
                .regions
                .iter()
                .any(|r| r.node == p.source_node && r.primitive == p.primitive)
            || classes.iter().any(|c| {
                c.node == p.node
                    && c.primitive == p.primitive
                    && c.manual
                    && c.kind != PartKind::Teeth
            })
        {
            continue;
        }
        let Some(prim) = doc
            .nodes()
            .nth(p.source_node)
            .and_then(|n| n.mesh())
            .and_then(|m| m.primitives().nth(p.primitive))
        else {
            continue;
        };
        let Some(raw) = prim.extras().as_ref() else {
            continue;
        };
        let Ok(extra) = serde_json::from_str::<Extras>(raw.get()) else {
            continue;
        };
        let Some(v) = vertices.get(p.vertex_start..p.vertex_start + p.vertex_count) else {
            continue;
        };
        let Some(ix) = indices.get(p.index_start..p.index_start + p.index_count) else {
            continue;
        };
        let Some(groups) = classify(extra.dental.arches, v, ix, p.vertex_start) else {
            continue;
        };
        for (kind, range) in groups {
            options.regions.push(FaceRegion {
                node: p.source_node,
                primitive: p.primitive,
                kind: kind.label().into(),
                vertices: range.map(|i| i as u32).collect(),
            });
        }
    }
    options
}

/// Body-only ARP has no dedicated dental bones. Reuse the same head/jaw
/// hierarchy as separate meshes before ARP collects the legacy bone closure.
pub(super) fn bind_combined(
    options: &FaceOptions,
    parts: &[MeshPart],
    classes: &[PartClassification],
    skeleton: &super::DraftSkeleton,
    vertices: &mut [Vertex],
) -> anyhow::Result<()> {
    use anyhow::Context;
    for (p, class) in parts.iter().zip(classes) {
        if p.is_body || !class.confirmed || class.kind != PartKind::Teeth {
            continue;
        }
        let rows = &mut vertices[p.vertex_start..p.vertex_start + p.vertex_count];
        let mut assigned = vec![false; rows.len()];
        for region in options
            .regions
            .iter()
            .filter(|r| r.node == p.source_node && r.primitive == p.primitive)
        {
            let Some(kind @ (PartKind::TeethUpper | PartKind::TeethLower | PartKind::Tongue)) =
                PartKind::from_label(&region.kind)
            else {
                continue;
            };
            let target = crate::face::parts::target_bone(kind, false, skeleton)
                .context("口腔区域缺少对应骨骼")?;
            let joint = skeleton
                .bones
                .iter()
                .position(|b| b.name == target)
                .context("口腔关节不存在")? as u32;
            for &local in &region.vertices {
                let i = local as usize;
                let v = rows.get_mut(i).context("口腔分区顶点越界")?;
                anyhow::ensure!(!assigned[i] || v.joints[0] == joint, "口腔分区绑定冲突");
                assigned[i] = true;
                v.joints = [joint; 4];
                v.weights = [1., 0., 0., 0.];
            }
        }
    }
    Ok(())
}

fn bounds(v: &[Vertex]) -> Option<(Vec3, Vec3)> {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = -lo;
    for row in v {
        let p = Vec3::from_array(row.position);
        if !p.is_finite() {
            return None;
        }
        lo = lo.min(p);
        hi = hi.max(p);
    }
    (hi.x > lo.x && hi.z > lo.z).then_some(((lo + hi) * 0.5, hi - lo))
}

fn classify(
    mut arches: [Arch; 2],
    v: &[Vertex],
    ix: &[u32],
    base: usize,
) -> Option<Vec<(PartKind, Range<usize>)>> {
    arches.sort_by_key(|a| a.start);
    let [a, b] = arches;
    if a.start != 0
        || a.end != b.start
        || b.end > v.len()
        || arches
            .iter()
            .any(|s| !(s.start < s.gums && s.gums < s.wall && s.wall <= s.end))
    {
        return None;
    }
    // glTF world coordinates are Y-up. Exclude the cavity wall from the height test.
    let (ca, sa) = bounds(&v[a.gums..a.wall])?;
    let (cb, sb) = bounds(&v[b.gums..b.wall])?;
    let width = sa.x.max(sb.x);
    if (ca.y - cb.y).abs() < width * 0.03 || (ca.x - cb.x).abs() > width * 0.25 {
        return None;
    }
    let (upper, lower) = if ca.y > cb.y { (a, b) } else { (b, a) };
    let mut groups = vec![
        (PartKind::TeethUpper, upper.start..upper.end),
        (PartKind::TeethLower, lower.start..lower.end),
    ];
    // Reject stale spans that would cut triangles. Check connectedness of the residual shell.
    let mut edges = vec![Vec::new(); v.len() - b.end];
    let mut seen = [false; 2];
    if ix.len() % 3 != 0 {
        return None;
    }
    for tri in ix.chunks_exact(3) {
        let mut ids = [0; 3];
        for (id, &raw) in ids.iter_mut().zip(tri) {
            *id = (raw as usize).checked_sub(base)?;
            if *id >= v.len() {
                return None;
            }
        }
        let side = |i| {
            if i < a.end {
                0
            } else if i < b.end {
                1
            } else {
                2
            }
        };
        let k = side(ids[0]);
        if ids.iter().any(|&i| side(i) != k) {
            return None;
        }
        if k < 2 {
            seen[k] = true;
        } else {
            let [x, y, z] = ids.map(|i| i - b.end);
            edges[x].extend([y, z]);
            edges[y].push(x);
            edges[z].push(x);
        }
    }
    if !seen.into_iter().all(|x| x) {
        return None;
    }
    if !edges.is_empty() {
        let (c, s) = bounds(&v[b.end..])?;
        let center = (ca + cb) * 0.5;
        if (c.x - center.x).abs() > width * 0.2
            || (c.y - center.y).abs() > width * 0.35
            || (c.z - center.z).abs() > width * 0.5
            || !(0.2..0.95).contains(&(s.x / width))
            || s.z < 0.35 * width
        {
            return None;
        }
        let mut visited = vec![false; edges.len()];
        let mut todo = vec![0];
        while let Some(i) = todo.pop() {
            if !std::mem::replace(&mut visited[i], true) {
                todo.extend(edges[i].iter().copied());
            }
        }
        if !visited.iter().all(|x| *x) {
            return None;
        }
        groups.push((PartKind::Tongue, b.end..v.len()));
    }
    Some(groups)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reversed_arch_order_and_invalid_spans() {
        let mut v = vec![Vertex::bound_to_root(0); 12];
        for (i, row) in v.iter_mut().enumerate() {
            row.position = [(i % 2) as f32, (i / 6) as f32, (i % 3) as f32];
        }
        let mut a = [
            Arch {
                start: 0,
                gums: 3,
                wall: 6,
                end: 6,
            },
            Arch {
                start: 6,
                gums: 9,
                wall: 12,
                end: 12,
            },
        ];
        let ix: Vec<u32> = (10..22).collect();
        let g = classify(a, &v, &ix, 10).unwrap();
        assert_eq!(g[0], (PartKind::TeethUpper, 6..12));
        assert_eq!(g[1], (PartKind::TeethLower, 0..6));
        assert!(classify(a, &v, &[10, 11, 16, 17, 18, 19], 10).is_none());
        a[0].end = 7;
        assert!(classify(a, &v, &ix, 10).is_none());
    }
    #[test]
    #[ignore = "requires a dental GLB fixture and isolated workspace"]
    fn dental_fixture() {
        let path = std::path::PathBuf::from(std::env::var_os("DENTAL_FIXTURE").unwrap());
        let m = super::super::load_glb(&path).unwrap();
        let loc = super::super::mouth::build_faceit_locators(&m);
        let counts = [
            loc.upper_teeth.unwrap().len(),
            loc.lower_teeth.unwrap().len(),
            loc.tongue.unwrap().len(),
        ];
        eprintln!("oral groups {counts:?}");
        assert_eq!(counts, [41898, 40858, 935]);
        let hair = m
            .parts
            .iter()
            .find(|p| p.node == "Baked hair cards")
            .unwrap();
        let oral = m.parts.iter().find(|p| p.node == "Teeth").unwrap();
        for p in [hair, oral] {
            let vs = &m.vertices[p.vertex_start..p.vertex_start + p.vertex_count];
            assert!(
                vs.iter().any(|v| v.color[0] > v.color[2] * 1.5
                    && v.tex_layer != super::super::NO_TEXTURE_LAYER)
            );
            if p.node == "Baked hair cards" {
                assert!(vs.iter().any(|v| v.color[3] < 0.5 && v.alpha_cutoff == -1.));
            }
        }
    }
}
