//! GLB splits vertices at UV/normal seams. Restore manifold edge pairs only on
//! the temporary body used for ARP Split Parts, then scatter back to GLB order.
use anyhow::{Result, ensure};
use glam::Vec3;
use std::collections::HashMap;

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while i != parent[i] {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

pub(super) fn topology(
    points: &[Vec3],
    triangles: &[[u32; 3]],
    counts: impl Iterator<Item = usize>,
) -> Result<(Vec<Vec3>, Vec<[u32; 3]>, Vec<usize>)> {
    let mut parts = Vec::with_capacity(points.len());
    for (id, count) in counts.enumerate() {
        parts.extend(std::iter::repeat_n(id, count));
    }
    ensure!(parts.len() == points.len(), "身体部件顶点数不匹配");
    let mut parent: Vec<_> = (0..points.len()).collect();
    let mut edges = HashMap::new();
    let key = |i: usize| {
        points[i]
            .to_array()
            .map(|x| if x == 0.0 { 0 } else { x.to_bits() })
    };
    for face in triangles {
        ensure!(
            face.iter().all(|&i| (i as usize) < points.len()),
            "身体三角面越界"
        );
        let [a, b, c] = face.map(|i| i as usize);
        for (i, j) in [(a, b), (b, c), (c, a)] {
            let (x, y) = (key(i), key(j));
            if x == y {
                continue;
            }
            let (lo, hi, u, v) = if x < y { (x, y, i, j) } else { (y, x, j, i) };
            let entry = edges
                .entry((parts[i], lo, hi))
                .or_insert((0usize, u, v, x < y, None));
            entry.0 += 1;
            if entry.0 == 2 && entry.3 != (x < y) {
                entry.4 = Some((u, v));
            }
        }
    }
    for (count, a, b, _, pair) in edges.into_values() {
        if let (2, Some((c, d))) = (count, pair) {
            for (i, j) in [(a, c), (b, d)] {
                let (u, v) = (root(&mut parent, i), root(&mut parent, j));
                parent[u.max(v)] = u.min(v);
            }
        }
    }
    let mut compact = Vec::new();
    let mut rows = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        let r = root(&mut parent, i);
        if r == i {
            rows.push(compact.len());
            compact.push(p);
        } else {
            rows.push(rows[r]);
        }
    }
    let faces = triangles
        .iter()
        .map(|t| t.map(|i| rows[i as usize] as u32))
        .collect();
    Ok((compact, faces, rows))
}

#[test]
fn only_join_opposite_edges_in_one_primitive() {
    let p = [
        Vec3::ZERO,
        Vec3::X,
        Vec3::Y,
        Vec3::X,
        Vec3::ZERO,
        -Vec3::Y,
        Vec3::ZERO,
    ];
    let t = [[0, 1, 2], [3, 4, 5]];
    let (_, faces, rows) = topology(&p, &t, [7].into_iter()).unwrap();
    assert_eq!(faces, [[0, 1, 2], [1, 0, 3]]);
    assert_eq!(rows, [0, 1, 2, 1, 0, 3, 4]);
    assert_eq!(topology(&p, &t, [3, 4].into_iter()).unwrap().0.len(), 7);
    assert_eq!(
        topology(&p, &[[0, 1, 2], [4, 3, 5]], [7].into_iter())
            .unwrap()
            .0
            .len(),
        7
    );
}
