//! Isolated regional selection. Candidate rows are never written to the project.
use super::*;
use std::path::Path;

fn blend(
    m: &Mesh,
    patch: &Patch,
    file: &Path,
    signature: u64,
    edge: [usize; 2],
    strength: f32,
) -> Result<Mesh> {
    let data = std::fs::read(file)?;
    ensure!(
        data.get(..8) == Some(signature.to_le_bytes().as_slice()),
        "candidate geometry or pose mismatch"
    );
    let word = |i: usize| -> Result<usize> {
        let bytes = data
            .get(8 + 4 * i..12 + 4 * i)
            .ok_or_else(|| anyhow::anyhow!("short candidate"))?;
        Ok(u32::from_le_bytes(bytes.try_into()?) as usize)
    };
    let mut distance = BTreeMap::new();
    let mut front = BTreeSet::from(edge);
    let mut level = 0;
    while !front.is_empty() {
        let mut next = BTreeSet::new();
        for v in front {
            if patch.active.contains(&v) && !distance.contains_key(&v) {
                distance.insert(v, level);
                next.extend(patch.ring[&v].iter().copied());
            }
        }
        front = next;
        level += 1;
    }
    let mut rows = BTreeMap::new();
    let mut shared = BTreeMap::new();
    for &i in &patch.active {
        let key = m.v[i].p.to_array().map(f32::to_bits);
        let first = *shared.entry(key).or_insert(i);
        if first != i {
            continue;
        }
        let d = *distance.get(&i).unwrap_or(&8) as f32;
        let t = ((9. - d) / 7.).clamp(0., 1.);
        let alpha = strength * t * t * (3. - 2. * t);
        let mut row = Row::new();
        for (j, w) in m.row(i) {
            *row.entry(j).or_default() += w * (1. - alpha);
        }
        let (a, b) = (word(i)?, word(i + 1)?);
        ensure!(b > a && b <= word(m.v.len() - 1)?);
        for k in a..b {
            let off = m.v.len() + 2 * k;
            let w = f32::from_bits(word(off + 1)? as u32);
            ensure!(w.is_finite() && w >= 0.);
            *row.entry(word(off)?).or_default() += alpha * w;
        }
        ensure!((row.values().sum::<f32>() - 1.).abs() < 1e-4);
        rows.insert(i, row);
    }
    for &i in &patch.active {
        let first = shared[&m.v[i].p.to_array().map(f32::to_bits)];
        if i != first {
            rows.insert(i, rows[&first].clone());
        }
    }
    Ok(patch.apply(m, &rows))
}

#[derive(Debug, Default, Copy, Clone)]
struct Quality {
    peak: f32,
    severe: usize,
    contacts: usize,
    folds: usize,
    compression: usize,
}
impl Quality {
    fn better(self, old: Self) -> bool {
        self.peak <= old.peak * 1.001
            && self.severe <= old.severe
            && self.contacts <= old.contacts
            && self.folds <= old.folds
            && self.compression <= old.compression
            && (self.severe < old.severe || self.contacts < old.contacts || self.folds < old.folds)
    }
}
fn assess(
    m: &Mesh,
    patch: &Patch,
    body: &[usize],
    poses: &[JointsUniform],
    history: &JointsUniform,
    label: &str,
) -> [Quality; 3] {
    let names = vec![label; poses.len()];
    let counts = contact::check(m, body, &patch.faces, poses, history, label, &names);
    let mut out = [Quality::default(); 3];
    for (k, p) in poses.iter().chain([history]).enumerate() {
        let q = &mut out[if k == poses.len() {
            2
        } else {
            usize::from(k % 5 == 0)
        }];
        q.contacts += counts[k].0;
        q.folds += counts[k].1;
        for &f in &patch.faces {
            let ids = m.tri[f].map(|v| v as usize);
            let s = scores(ids.map(|i| m.v[i].p), ids.map(|i| moved(m, p, i)));
            assert!(s.iter().all(|v| v.is_finite()));
            q.peak = q.peak.max(s[0]);
            q.severe += usize::from(s[0] >= 2. || s[2] >= 3.);
            // Count extreme shrinkage separately from ordinary joint compression.
            q.compression += usize::from(s[1] >= 4. || s[3] >= 6.);
        }
    }
    out
}
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn select(
    m: &Mesh,
    range: Range<usize>,
    edge: [usize; 2],
    body: &[usize],
    poses: &[JointsUniform],
    history: &JointsUniform,
    dir: &Path,
    sig: u64,
) -> Result<Mesh> {
    let patch = Patch::new(m, range, edge, 8);
    let baseline = assess(m, &patch, body, poses, history, "A");
    eprintln!(
        "region A vertices={} faces={} {:?}",
        patch.active.len(),
        patch.faces.len(),
        baseline
    );
    let mut best = None;
    let train: Vec<_> = poses
        .iter()
        .enumerate()
        .filter_map(|(i, p)| (i % 5 != 0).then_some(p))
        .collect();
    for (label, amount) in [
        ("B", 1.),
        ("C", 1.),
        ("D", 1.),
        ("B", 0.65),
        ("C", 0.65),
        ("D", 0.65),
        ("joint", 1.),
    ] {
        let candidate = if label == "joint" {
            joint_trial::solve(&patch, m, &patch.solve(m, 80, 0.), &train)
        } else {
            blend(
                m,
                &patch,
                &dir.join(label).join("region-rows.bin"),
                sig,
                edge,
                amount,
            )?
        };
        let q = assess(&candidate, &patch, body, poses, history, label);
        let peak = poses
            .iter()
            .map(|p| stretch(&candidate, p, edge))
            .fold(0f32, f32::max);
        eprintln!(
            "region {label} {amount} edge={peak:.3} history={:.3} {:?}",
            stretch(&candidate, history, edge),
            q
        );
        let rank = (q[0].contacts, q[0].folds, q[0].severe, q[0].compression);
        if q[0].better(baseline[0]) && best.as_ref().is_none_or(|(prior, _, _, _)| rank < *prior) {
            best = Some((rank, format!("{label}@{amount}"), q, candidate));
        }
    }
    if let Some((_, name, q, candidate)) = best {
        let ok = (1..3).all(|i| {
            q[i].better(baseline[i])
                || (q[i].peak <= baseline[i].peak * 1.001
                    && q[i].severe == baseline[i].severe
                    && q[i].contacts == baseline[i].contacts
                    && q[i].folds == baseline[i].folds
                    && q[i].compression <= baseline[i].compression)
        });
        eprintln!("region winner {name} holdout={ok}");
        if ok {
            return Ok(candidate);
        }
    }
    eprintln!("region fallback A");
    Ok(patch.apply(m, &BTreeMap::new()))
}
#[test]
fn reject_regression() {
    let q = Quality {
        peak: 17.,
        contacts: 3,
        folds: 3,
        severe: 3,
        compression: 3,
    };
    let good = Quality {
        peak: 2.,
        severe: 1,
        ..q
    };
    assert!(good.better(q));
    assert!(!Quality { folds: 4, ..good }.better(q));
    assert!(
        !Quality {
            contacts: 4,
            ..good
        }
        .better(q)
    );
    assert!(
        !Quality {
            compression: 4,
            ..good
        }
        .better(q)
    );
}
