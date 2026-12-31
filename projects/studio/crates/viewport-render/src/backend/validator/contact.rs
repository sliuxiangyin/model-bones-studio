//! Strict transverse intersections and new sharp dihedrals on a frozen patch.
use super::*;
#[cfg(test)]
use std::collections::{BTreeMap, BTreeSet};
#[path = "garments.rs"]
mod garments;
pub(super) use garments::Scan;
type Tri = [Vec3; 3];
fn normal([a, b, c]: Tri) -> Vec3 {
    (b - a).cross(c - a).normalize_or_zero()
}
fn pierce(t: Tri, [a, b, c]: Tri) -> bool {
    let [a, b, c] = [a, b, c].map(|p| p.as_dvec3());
    let u = b - a;
    let v = c - a;
    (0..3).any(|i| {
        let p = t[i].as_dvec3();
        let d = t[(i + 1) % 3].as_dvec3() - p;
        let h = d.cross(v);
        let det = u.dot(h);
        if det.abs() < 1e-20 {
            return false;
        }
        let s = p - a;
        let q = s.cross(u);
        let x = s.dot(h) / det;
        let y = d.dot(q) / det;
        let z = v.dot(q) / det;
        x > 1e-7 && y > 1e-7 && x + y < 1. - 1e-7 && z > 1e-7 && z < 1. - 1e-7
    })
}
fn bounds([a, b, c]: Tri) -> (Vec3, Vec3) {
    (a.min(b).min(c), a.max(b).max(c))
}
fn overlaps((l, h): (Vec3, Vec3), (a, b): (Vec3, Vec3)) -> bool {
    l.cmple(b).all() && a.cmple(h).all()
}
fn folded(a: Tri, b: Tri) -> bool {
    normal(a).dot(normal(b)) < -0.8660254
}
#[cfg(test)]
pub(super) fn check(
    m: &Mesh,
    body: &[usize],
    ids: &[usize],
    pal: &[JointsUniform],
    historical: &JointsUniform,
    group: &str,
    names: &[&str],
) -> Vec<(usize, usize)> {
    let mut counts = Vec::new();
    let mut pos: Vec<_> = m.v.iter().map(|v| v.p).collect();
    let mut vertices = BTreeSet::new();
    for &i in body.iter().chain(ids) {
        vertices.extend(m.tri[i]);
    }
    let faces = |p: &[Vec3], i: usize| m.tri[i].map(|j| p[j as usize]);
    let mut edges = BTreeMap::<_, Vec<usize>>::new();
    for &i in ids {
        let t = m.tri[i];
        for j in 0..3 {
            let mut e = [t[j], t[(j + 1) % 3]];
            e.sort();
            edges.entry(e).or_default().push(i);
        }
    }
    let pairs: Vec<_> = edges
        .values()
        .filter(|v| v.len() == 2 && normal(faces(&pos, v[0])).dot(normal(faces(&pos, v[1]))) > 0.5)
        .map(|v| (v[0], v[1]))
        .collect();
    let mut rest = BTreeSet::new();
    let mut all = BTreeSet::new();
    let mut folds = BTreeSet::new();
    let mut worst = (0, 0);
    let mut n = 0;
    let mut poses = 0;
    for k in 0..=pal.len() + 1 {
        if k > 0 {
            let p = pal.get(k - 1).unwrap_or(historical);
            for &v in &vertices {
                let i = v as usize;
                pos[i] = p.position(m.v[i].p, m.row(i));
            }
        }
        let mut region = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let patch: Vec<_> = ids
            .iter()
            .map(|&i| {
                let t = faces(&pos, i);
                let b = bounds(t);
                region = (region.0.min(b.0), region.1.max(b.1));
                (i, t, b)
            })
            .collect();
        let near: Vec<_> = body
            .iter()
            .filter_map(|&i| {
                let t = faces(&pos, i);
                let b = bounds(t);
                overlaps(region, b).then_some((t, b))
            })
            .collect();
        let mut hit = BTreeSet::new();
        for (i, t, b) in patch {
            if near
                .iter()
                .any(|&(s, a)| overlaps(a, b) && (pierce(t, s) || pierce(s, t)))
            {
                hit.insert(i);
            }
        }
        if k == 0 {
            rest = hit;
            continue;
        }
        let sharp: BTreeSet<_> = pairs
            .iter()
            .copied()
            .filter(|&(a, b)| folded(faces(&pos, a), faces(&pos, b)))
            .collect();
        counts.push((hit.difference(&rest).count(), sharp.len()));
        if k > pal.len() {
            eprintln!(
                "contact {group} rest={} unique={} new={} poses={poses} faceposes={n} worst={:?} folds={}/{} history={} historyfold={}",
                rest.len(),
                all.len(),
                all.difference(&rest).count(),
                (worst.0, names[worst.1]),
                folds.len(),
                pairs.len(),
                hit.len(),
                sharp.len()
            );
            break;
        }
        if hit.len() > worst.0 {
            worst = (hit.len(), k - 1);
        }
        n += hit.len();
        poses += usize::from(!hit.is_empty());
        all.extend(hit);
        folds.extend(sharp);
    }
    counts
}
#[test]
fn crossing_and_fold() {
    let a = [Vec3::ZERO, Vec3::X, Vec3::Y];
    let p = Vec3::new(0.2, 0.2, 0.);
    let b = [p - Vec3::Z, p + Vec3::Z, Vec3::Y];
    assert!(pierce(b, a));
    assert!(!pierce(a, a));
    assert!(!pierce(b.map(|x| x + Vec3::X), a));
    assert!(folded(a, [Vec3::X, Vec3::ZERO, Vec3::Y + 0.1 * Vec3::Z]));
    assert!(!folded(a, a));
}
