//! Test-only local weight trials. All vertex ids in the solver refer to the snapshot.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
type Row = BTreeMap<usize, f32>;
#[path = "joint_trial.rs"]
mod joint_trial;
#[path = "regional.rs"]
mod regional;
pub(super) use regional::select;
struct Patch {
    ring: BTreeMap<usize, BTreeSet<usize>>,
    active: BTreeSet<usize>,
    faces: Vec<usize>,
}
impl Patch {
    fn new(m: &Mesh, range: Range<usize>, edge: [usize; 2], radius: usize) -> Self {
        let mut ring = BTreeMap::<usize, BTreeSet<usize>>::new();
        let mut incidence = BTreeMap::new();
        let name = &m.parts.iter().find(|(_, r, _)| r == &range).unwrap().0;
        let faces: Vec<_> = m
            .parts
            .iter()
            .filter(|(n, _, _)| n == name)
            .flat_map(|(_, r, _)| r.clone())
            .collect();
        let mut duplicates = BTreeMap::<_, BTreeSet<usize>>::new();
        for &i in &faces {
            let t = m.tri[i].map(|x| x as usize);
            for k in 0..3 {
                let a = t[k];
                let b = t[(k + 1) % 3];
                ring.entry(a).or_default().insert(b);
                ring.entry(b).or_default().insert(a);
                *incidence.entry([a.min(b), a.max(b)]).or_insert(0) += 1;
            }
        }
        // Synchronize coincident, identically weighted splits within this object.
        for &x in ring.keys() {
            duplicates
                .entry(m.v[x].p.to_array().map(f32::to_bits))
                .or_default()
                .insert(x);
        }
        let mut twins = BTreeMap::new();
        let mut linked = Vec::new();
        let mut locked = BTreeSet::new();
        for (pair, n) in incidence {
            if n > 2 {
                locked.extend(pair);
            }
        }
        let mut seen = BTreeSet::new();
        for (&i, _) in &ring {
            if m.row(i).next().is_none() {
                locked.insert(i);
            }
        }
        for group in duplicates.into_values().filter(|g| g.len() > 1) {
            let first = *group.first().unwrap();
            if group
                .iter()
                .any(|&x| locked.contains(&x) || !m.row(x).eq(m.row(first)))
            {
                locked.extend(group);
                continue;
            }
            let union = group
                .iter()
                .flat_map(|x| ring[x].iter().copied())
                .collect::<BTreeSet<_>>();
            for &x in &group {
                ring.insert(x, union.clone());
                twins.insert(x, group.clone());
            }
            linked.push(group);
        }
        let mut front = BTreeSet::from(edge);
        for _ in 0..=radius {
            let mut next = BTreeSet::new();
            for i in front {
                if !locked.contains(&i) && seen.insert(i) {
                    if let Some(group) = twins.get(&i) {
                        seen.extend(group.iter().copied());
                    }
                    next.extend(ring[&i].iter().copied());
                }
            }
            front = next;
        }
        let faces = faces
            .into_iter()
            .filter(|&i| m.tri[i].iter().any(|&v| seen.contains(&(v as usize))))
            .collect();
        eprintln!(
            "trial linked={} seed_neighbors={:?}",
            linked.iter().filter(|g| !g.is_disjoint(&seen)).count(),
            edge.map(|x| ring[&x].len())
        );
        Self {
            ring,
            active: seen,
            faces,
        }
    }
    fn solve(&self, m: &Mesh, steps: usize, anchor: f32) -> Mesh {
        let mut rows = BTreeMap::new();
        for &x in &self.active {
            for &y in &self.ring[&x] {
                rows.entry(y).or_insert_with(|| m.row(y).collect::<Row>());
            }
            rows.entry(x).or_insert_with(|| m.row(x).collect());
        }
        let initial = rows.clone();
        // Jacobi relaxation with inverse-length conductance. Fixed perimeter,
        // either a data term at every interior vertex or harmonic extension.
        for _ in 0..steps {
            let mut update = Vec::new();
            for &x in &self.active {
                let mut row = Row::new();
                for &y in &self.ring[&x] {
                    let d = m.v[x].p.distance(m.v[y].p);
                    for (&j, &w) in &rows[&y] {
                        *row.entry(j).or_default() += w / d;
                    }
                }
                let sum = row.values().sum::<f32>();
                if sum == 0. {
                    continue;
                }
                for w in row.values_mut() {
                    *w *= (1. - anchor) / sum;
                }
                for (&j, &w) in &initial[&x] {
                    *row.entry(j).or_default() += anchor * w;
                }
                update.push((x, row));
            }
            rows.extend(update);
        }
        self.apply(m, &rows)
    }
    fn guarded(&self, m: &Mesh, proposal: &Mesh, palettes: &[JointsUniform]) -> Mesh {
        let mut rows = BTreeMap::new();
        let mut groups = BTreeMap::<_, Vec<usize>>::new();
        for &x in &self.active {
            groups
                .entry(m.v[x].p.to_array().map(f32::to_bits))
                .or_default()
                .push(x);
        }
        for group in groups.values() {
            let x = group[0];
            let faces: Vec<_> = self
                .faces
                .iter()
                .copied()
                .filter(|&i| m.tri[i].iter().any(|&v| group.contains(&(v as usize))))
                .collect();
            let at = |i: usize, pal: &JointsUniform, trial: Option<&Row>| {
                let t = m.tri[i].map(|v| v as usize);
                let rest = t.map(|v| m.v[v].p);
                let deformed = t.map(|v| {
                    let row = if group.contains(&v) {
                        trial
                    } else {
                        rows.get(&v)
                    };
                    if let Some(w) = row {
                        pal.position(m.v[v].p, w.iter().map(|(&k, &a)| (k, a)))
                    } else {
                        moved(m, pal, v)
                    }
                });
                scores(rest, deformed)
            };
            let mut cases = Vec::new();
            for pal in palettes {
                for &i in &faces {
                    let t = m.tri[i].map(|v| v as usize);
                    let original = scores(t.map(|v| m.v[v].p), t.map(|v| moved(m, pal, v)));
                    cases.push((i, pal, original, at(i, pal, None)));
                }
            }
            let mut best = None;
            let mut gain = 0.;
            'trial: for alpha in [1., 0.75, 0.5, 0.25, 0.125, 0.0625, 0.03125, 0.015625] {
                let mut row = Row::new();
                for (j, w) in m.row(x) {
                    row.insert(j, (1. - alpha) * w);
                }
                for (j, w) in proposal.row(x) {
                    *row.entry(j).or_default() += alpha * w;
                }
                row.retain(|_, a| *a > 1e-6);
                let sum = row.values().sum::<f32>();
                for w in row.values_mut() {
                    *w /= sum;
                }
                let mut delta = 0.;
                for &(i, pal, original, current) in &cases {
                    let next = at(i, pal, Some(&row));
                    for k in 0..4 {
                        if !next[k].is_finite()
                            || (original[k] < LIMIT[k] && next[k] >= LIMIT[k])
                            || (original[k] >= LIMIT[k] && next[k] > original[k] * 1.05)
                        {
                            continue 'trial;
                        }
                        let loss = |a: f32| (a / LIMIT[k] - 1.).max(0.).powi(2);
                        delta += loss(current[k]) - loss(next[k]);
                    }
                }
                if delta > gain {
                    gain = delta;
                    best = Some(row);
                }
            }
            if let Some(row) = best {
                for &v in group {
                    rows.insert(v, row.clone());
                }
            }
        }
        eprintln!("trial guarded changed={}", rows.len());
        self.apply(m, &rows)
    }
    fn apply(&self, m: &Mesh, rows: &BTreeMap<usize, Row>) -> Mesh {
        self.pack(m, rows, false)
    }
    fn pack(&self, m: &Mesh, rows: &BTreeMap<usize, Row>, normalized: bool) -> Mesh {
        let mut v = m.v.clone();
        let mut w = vec![];
        for i in 0..v.len() - 1 {
            v[i].start = w.len() as u32;
            if self.active.contains(&i) && rows.contains_key(&i) {
                let row = &rows[&i];
                let sum = row.values().filter(|&&a| a > 1e-6).sum::<f32>();
                assert!(sum.is_finite() && sum > 0.);
                for (&j, &a) in row {
                    if normalized {
                        assert!(a.is_finite() && a > 0.);
                        w.push([j as u32, a.to_bits()]);
                    } else if a > 1e-6 {
                        w.push([j as u32, (a / sum).to_bits()]);
                    }
                }
            } else {
                w.extend_from_slice(&m.w[m.v[i].start as usize..m.v[i + 1].start as usize]);
            }
        }
        v.last_mut().unwrap().start = w.len() as u32;
        Mesh {
            v,
            w,
            tri: m.tri.clone(),
            parts: m.parts.clone(),
            skipped: m.skipped,
        }
    }
}
fn moved(m: &Mesh, p: &JointsUniform, x: usize) -> Vec3 {
    p.position(m.v[x].p, m.row(x))
}
fn stretch(m: &Mesh, p: &JointsUniform, [x, y]: [usize; 2]) -> f32 {
    moved(m, p, x).distance(moved(m, p, y)) / m.v[x].p.distance(m.v[y].p)
}
fn counts(peaks: &[Peak], faces: &[usize]) -> [usize; 4] {
    std::array::from_fn(|k| {
        faces
            .iter()
            .filter(|&&i| peaks[i].value[k] >= LIMIT[k])
            .count()
    })
}
fn regressions(
    m: &Mesh,
    candidate: &Mesh,
    palettes: &[JointsUniform],
    faces: &[usize],
) -> (usize, usize, usize) {
    let (mut added, mut cleared, mut worse) = (0, 0, 0);
    for pal in palettes {
        for &i in faces {
            let ids = m.tri[i].map(|j| j as usize);
            let rest = ids.map(|j| m.v[j].p);
            let evaluate = |mesh: &Mesh| scores(rest, ids.map(|j| moved(mesh, pal, j)));
            let a = evaluate(m);
            let b = evaluate(candidate);
            for k in 0..4 {
                if a[k] < LIMIT[k] && b[k] >= LIMIT[k] {
                    added += 1;
                }
                if a[k] >= LIMIT[k] && b[k] < LIMIT[k] {
                    cleared += 1;
                }
                if a[k] >= LIMIT[k] && b[k] > a[k] * 1.05 {
                    worse += 1;
                }
            }
        }
    }
    (added, cleared, worse)
}
pub(super) fn reference_faces(m: &Mesh, range: Range<usize>, edge: [usize; 2]) -> Vec<usize> {
    Patch::new(m, range, edge, 5).faces
}
pub(super) fn compare(
    r: &GpuRenderer,
    m: &Mesh,
    palettes: &[JointsUniform],
    holdout: &JointsUniform,
    original: &[Peak],
) -> Result<()> {
    // Regression fixture only. No model-specific inputs in Patch.
    let (_, range, base) = m
        .parts
        .iter()
        .find(|(name, range, base)| {
            name.contains("crop top")
                && range.clone().any(|i| {
                    [35191, 35192]
                        .iter()
                        .all(|v| m.tri[i].contains(&((*base + v) as u32)))
                })
        })
        .unwrap();
    let edge = [base + 35191, base + 35192];
    let peak = |mesh: &Mesh| {
        palettes
            .iter()
            .map(|p| stretch(mesh, p, edge))
            .fold(0., f32::max)
    };
    let patch = Patch::new(m, range.clone(), edge, 5);
    assert!(edge.iter().all(|v| patch.active.contains(v)));
    eprintln!(
        "trial original vertices={} faces={} peak={} historical={} alarms={:?}",
        patch.active.len(),
        patch.faces.len(),
        peak(m),
        stretch(m, holdout, edge),
        counts(original, &patch.faces)
    );
    let mut improved = false;
    for (name, steps, anchor) in [
        ("smooth", 4, 0.2),
        ("harmonic", 80, 0.),
        ("guarded", 80, 0.),
        ("joint", 80, 0.),
        ("joint_all", 80, 0.),
    ] {
        let proposal = patch.solve(m, steps, anchor);
        let candidate = if name == "guarded" {
            patch.guarded(m, &proposal, palettes)
        } else if name.starts_with("joint") {
            let train: Vec<_> = palettes
                .iter()
                .enumerate()
                .filter_map(|(i, p)| (name == "joint_all" || i % 5 != 0).then_some(p))
                .collect();
            let now = std::time::Instant::now();
            let trial = joint_trial::solve(&patch, m, &proposal, &train);
            eprintln!("joint train={} elapsed={:?}", train.len(), now.elapsed());
            trial
        } else {
            proposal
        };
        let mut seam = BTreeMap::new();
        for &v in &patch.active {
            let key = m.v[v].p.to_array().map(f32::to_bits);
            if let Some(other) = seam.insert(key, v) {
                assert!(candidate.row(v).eq(candidate.row(other)));
            }
        }
        for i in 0..m.v.len() - 1 {
            if patch.active.contains(&i) {
                assert!((candidate.row(i).map(|(_, w)| w).sum::<f32>() - 1.).abs() < 1e-5);
            } else {
                assert!(m.row(i).eq(candidate.row(i)));
            }
        }
        let result = gpu::run(&r.device, &r.queue, &candidate, palettes)?;
        let local: BTreeSet<_> = patch.faces.iter().copied().collect();
        for (i, p) in result.iter().enumerate() {
            if !local.contains(&i) {
                assert_eq!(p.value, original[i].value);
            }
        }
        let reg = regressions(m, &candidate, palettes, &patch.faces);
        let p = peak(&candidate);
        let h = stretch(&candidate, holdout, edge);
        eprintln!(
            "trial {name} peak={p} historical={h} alarms={:?} added/cleared/worse={reg:?} rows={:?}",
            counts(&result, &patch.faces),
            edge.map(|x| candidate.row(x).collect::<Vec<_>>())
        );
        let validation = regressions(m, &candidate, std::slice::from_ref(holdout), &patch.faces);
        eprintln!("trial {name} holdout added/cleared/worse={validation:?}");
        if name == "guarded" {
            assert_eq!((reg.0, reg.2), (0, 0));
        }
        if name.starts_with("joint") {
            let mut split = [(0, 0, 0); 2];
            for (i, pal) in palettes.iter().enumerate() {
                let stats = regressions(m, &candidate, std::slice::from_ref(pal), &patch.faces);
                let total = &mut split[usize::from(i % 5 == 0)];
                total.0 += stats.0;
                total.1 += stats.1;
                total.2 += stats.2;
            }
            eprintln!("joint train/test={split:?}");
            assert_eq!((split[0].0, split[0].2), (0, 0));
            let safe = reg.0 == 0
                && reg.2 == 0
                && validation.0 == 0
                && validation.2 == 0
                && p < peak(m)
                && h < stretch(m, holdout, edge);
            if name == "joint_all" {
                assert_eq!((reg.0, reg.2), (0, 0));
            }
            let selected = if safe { &candidate } else { m };
            eprintln!(
                "{name} passes regression gate={safe} selected peak={}",
                peak(selected)
            );
            if !safe {
                assert_eq!(selected.w, m.w);
            }
        }
        improved |= p < peak(m) && h < stretch(m, holdout, edge);
    }
    ensure!(improved, "No local improvement");
    Ok(())
}
