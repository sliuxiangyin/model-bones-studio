//! Joint block search on the exact DQS/LBS deformation. Only training poses enter this file.
use super::*;

fn blend(a: &Row, b: &Row, t: f32) -> Row {
    let mut w = Row::new();
    for (&j, &x) in a {
        *w.entry(j).or_default() += (1. - t) * x;
    }
    for (&j, &x) in b {
        *w.entry(j).or_default() += t * x;
    }
    w.retain(|_, x| *x > 1e-6);
    let sum = w.values().sum::<f32>();
    for x in w.values_mut() {
        *x /= sum;
    }
    w
}
fn distance(a: &Row, b: &Row) -> f32 {
    a.iter()
        .map(|(j, x)| (x - b.get(j).copied().unwrap_or_default()).powi(2))
        .sum::<f32>()
        + b.iter()
            .filter(|(j, _)| !a.contains_key(j))
            .map(|(_, x)| x * x)
            .sum::<f32>()
}
fn loss(s: [f32; 4]) -> f64 {
    s.into_iter()
        .zip(LIMIT)
        .map(|(x, t)| ((x as f64 / t as f64 - 1.).max(0.)).powi(2))
        .sum()
}
fn allowed(start: [f32; 4], after: [f32; 4]) -> bool {
    (0..4).all(|k| {
        after[k].is_finite()
            && if start[k] < LIMIT[k] {
                after[k] < LIMIT[k]
            } else {
                after[k] <= start[k] * 1.05
            }
    })
}
struct Frame<'a> {
    pal: &'a JointsUniform,
    xyz: Vec<Vec3>,
    baseline: Vec<[f32; 4]>,
}

pub(super) fn solve(patch: &Patch, m: &Mesh, target: &Mesh, train: &[&JointsUniform]) -> Mesh {
    // Collapse split vertices only when patch construction has synchronized them.
    let vertices: BTreeSet<_> = patch
        .faces
        .iter()
        .flat_map(|&i| m.tri[i].map(|v| v as usize))
        .collect();
    let mut slots = BTreeMap::new();
    let mut unique = vec![];
    let mut lookup = BTreeMap::new();
    for x in vertices {
        let key = (
            m.v[x].p.to_array().map(f32::to_bits),
            (!patch.active.contains(&x)).then_some(x),
        );
        let id = *slots.entry(key).or_insert_with(|| {
            unique.push(x);
            unique.len() - 1
        });
        lookup.insert(x, id);
    }
    let pos: Vec<_> = unique.iter().map(|&x| m.v[x].p).collect();
    let faces: Vec<_> = patch
        .faces
        .iter()
        .map(|&i| m.tri[i].map(|v| lookup[&(v as usize)]))
        .collect();
    let rest: Vec<_> = faces.iter().map(|t| t.map(|x| pos[x])).collect();
    let mut frames: Vec<_> = train
        .iter()
        .map(|&pal| {
            let xyz: Vec<_> = unique.iter().map(|&x| moved(m, pal, x)).collect();
            let baseline = faces
                .iter()
                .enumerate()
                .map(|(i, t)| scores(rest[i], t.map(|v| xyz[v])))
                .collect();
            Frame { pal, xyz, baseline }
        })
        .collect();
    let original: Vec<Row> = unique.iter().map(|&x| m.row(x).collect()).collect();
    let goal: Vec<Row> = unique.iter().map(|&x| target.row(x).collect()).collect();
    let mut rows = original.clone();
    let active = |x: usize| patch.active.contains(&unique[x]);
    let mut groups = BTreeSet::new();
    for t in &faces {
        for k in 0..3 {
            let [a, b] = [t[k], t[(k + 1) % 3]];
            if active(a) && active(b) {
                groups.insert(vec![a.min(b), a.max(b)]);
            }
        }
        if t.iter().copied().all(active) {
            let mut g = t.to_vec();
            g.sort_unstable();
            groups.insert(g);
        }
    }
    for i in 0..unique.len() {
        if active(i) {
            let mut g = BTreeSet::from([i]);
            for _ in 0..2 {
                let prev = g.clone();
                for t in &faces {
                    if t.iter().any(|v| prev.contains(v)) {
                        g.extend(t.iter().copied().filter(|&x| active(x)));
                    }
                }
                groups.insert(g.iter().copied().collect());
            }
        }
    }
    let mut blocks = Vec::new();
    for group in groups {
        let mut affected = vec![];
        let mut priority = 0.;
        for (i, t) in faces.iter().enumerate() {
            if t.iter().any(|x| group.contains(x)) {
                affected.push(i);
                for frame in &frames {
                    priority += loss(frame.baseline[i]);
                }
            }
        }
        if priority > 0. && group.len() >= 2 {
            blocks.push((priority / group.len() as f64, group, affected));
        }
    }
    blocks.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut accepted = 0;
    for pass in 0..3 {
        for (_, group, affected) in &blocks {
            let mut avg = Row::new();
            for &x in group {
                for (&j, &w) in &rows[x] {
                    *avg.entry(j).or_default() += w / group.len() as f32;
                }
            }
            let mut best_gain = 1e-6;
            let mut best = None;
            let mut scratch = vec![Vec3::ZERO; unique.len()];
            let mut member = vec![false; unique.len()];
            for &x in group {
                member[x] = true;
            }
            let mut current = 0.;
            for f in &frames {
                for &i in affected {
                    current += loss(scores(rest[i], faces[i].map(|x| f.xyz[x])));
                }
            }
            if current < 1e-6 {
                continue;
            }
            for mode in 0..2 {
                'step: for alpha in [
                    0.75,
                    0.375,
                    0.1875,
                    0.09375,
                    0.046875,
                    0.0234375,
                    0.01171875,
                    0.005859375,
                ] {
                    let proposal: Vec<_> = group
                        .iter()
                        .map(|&x| blend(&rows[x], if mode == 0 { &goal[x] } else { &avg }, alpha))
                        .collect();
                    let mut gain = current;
                    for (&x, row) in group.iter().zip(&proposal) {
                        gain += 0.25
                            * (distance(&original[x], &rows[x]) - distance(&original[x], row))
                                as f64;
                        gain +=
                            0.025 * (distance(&goal[x], &rows[x]) - distance(&goal[x], row)) as f64;
                    }
                    for f in &frames {
                        for (&x, row) in group.iter().zip(&proposal) {
                            scratch[x] = f.pal.position(pos[x], row.iter().map(|(&j, &a)| (j, a)));
                        }
                        for &i in affected {
                            let s = scores(
                                rest[i],
                                faces[i].map(|x| if member[x] { scratch[x] } else { f.xyz[x] }),
                            );
                            if !allowed(f.baseline[i], s) {
                                continue 'step;
                            }
                            gain -= loss(s);
                            if gain <= best_gain {
                                continue 'step;
                            }
                        }
                    }
                    if gain > best_gain {
                        best_gain = gain;
                        best = Some(proposal);
                    }
                }
            }
            if let Some(proposal) = best {
                accepted += 1;
                for (&x, row) in group.iter().zip(proposal) {
                    for f in &mut frames {
                        f.xyz[x] = f.pal.position(pos[x], row.iter().map(|(&j, &a)| (j, a)));
                    }
                    rows[x] = row;
                }
            }
        }
        eprintln!("joint pass={} cumulative accepted={accepted}", pass + 1);
    }
    let update = patch
        .active
        .iter()
        .filter_map(|&x| {
            let i = lookup[&x];
            (rows[i] != original[i]).then(|| (x, rows[i].clone()))
        })
        .collect::<BTreeMap<_, _>>();
    eprintln!("joint blocks={} changed={}", blocks.len(), update.len());
    // Keep exactly the values evaluated in the line search. A second normalization
    // can move a nearly collapsed triangle across an alarm threshold.
    let result = patch.pack(m, &update, true);
    for frame in &frames {
        for (i, &x) in unique.iter().enumerate() {
            assert_eq!(frame.xyz[i], moved(&result, frame.pal, x));
        }
    }
    result
}

#[test]
fn objective_guards_each_metric() {
    assert!(!allowed([9., 1., 1., 1.], [1., 2., 1., 1.]));
    assert!(!allowed([1., 1., 3., 1.], [1., 1., 3.2, 1.]));
    assert!(allowed([9., 1., 1., 1.], [3., 1., 1., 1.]));
    assert!(loss([9., 1., 1., 1.]) > loss([3., 1., 1., 1.]));
}
