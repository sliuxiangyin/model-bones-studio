//! Three sparse corrective targets on top of the ordinary linear blink.
use super::*;
use std::collections::BTreeMap;
pub type Stages = BTreeMap<usize, [[f32; 3]; 3]>;

pub fn sample(row: &[[f32; 3]; 3], weight: f32) -> Vec3 {
    let mut d = Vec3::ZERO;
    for (k, v) in row.iter().enumerate() {
        d += Vec3::from(*v) * (1. - (weight * 4. - (k + 1) as f32).abs()).max(0.);
    }
    d
}

pub(super) fn stages(
    project: &Project,
    arcs: &[Vec<usize>; 2],
    band: &[usize],
    depth: &[usize],
    pairs: &[[usize; 2]],
    targets: &[Vec3],
    delta: &mut [Vec3],
    width: f32,
) -> Stages {
    let p = &project.positions;
    let gap = |pair: &[usize; 2]| (p[pair[0]].z - p[pair[1]].z).max(0.);
    let max_gap = pairs.iter().map(gap).fold(0f32, f32::max).max(width * 0.01);
    let mut timing = vec![1.; p.len()];
    // A shared contact time per pair. Shorter travel near the canthi ends earlier.
    for side in 0..2 {
        let arc = &arcs[side];
        let mut a = 0;
        for pair in pairs.windows(2) {
            let b = arc.iter().position(|&i| i == pair[1][side]).unwrap();
            for j in a..=b {
                let t = (j - a) as f32 / (b - a) as f32;
                timing[arc[j]] = ((gap(&pair[0]) * (1. - t) + gap(&pair[1]) * t) / max_gap)
                    .sqrt()
                    .clamp(0.25, 1.);
            }
            a = b;
        }
    }
    let (side, mut constrain) = contact_guard(project, arcs, band, depth, width, &mut timing);
    let mut rows = Stages::new();
    let mut frames = Vec::new();
    for k in 0..3 {
        let t = (k + 1) as f32 * 0.25;
        let mut frame: Vec<_> = delta.iter().map(|d| *d * t).collect();
        for &i in band {
            frame[i] = delta[i] * (t / timing[i]).min(1.);
        }
        // Screen the displacement, preserving the paired rim as hard constraints.
        for _ in 0..10 {
            for &i in band {
                if depth[i] == 0 || depth[i] > 10 {
                    continue;
                }
                let row = &project.edges[i];
                let avg =
                    row.iter().map(|&j| frame[j] - delta[j] * t).sum::<Vec3>() / row.len() as f32;
                frame[i] = delta[i] * t + avg * 0.94;
            }
        }
        // Project protruding skin onto its side of the moving contact envelope.
        for &i in band {
            if side[i] == 0 || depth[i] == 0 || depth[i] > 6 {
                continue;
            }
            let q = p[i] + frame[i];
            let x = q.x.abs();
            let Some(j) = targets
                .windows(2)
                .position(|w| w[0].x.abs() <= x && x <= w[1].x.abs())
            else {
                continue;
            };
            let [a, b] = [targets[j], targets[j + 1]];
            let alpha = (x - a.x.abs()) / (b.x.abs() - a.x.abs());
            let seam = a.lerp(b, alpha);
            if (q.y - seam.y).abs() > width * 0.22 {
                continue;
            }
            let sign = side[i] as f32;
            let rest_clearance = ((p[i].z - seam.z) * sign).min(0.);
            let limit = rest_clearance * (1. - t);
            let intrusion = (limit - (q.z - seam.z) * sign).max(0.);
            frame[i].z += sign * intrusion;
        }
        constrain(&mut frame);
        frames.push(frame);
    }
    constrain(delta);
    for (k, frame) in frames.iter().enumerate() {
        let t = (k + 1) as f32 * 0.25;
        for &i in band {
            let v = frame[i] - delta[i] * t;
            if v.length_squared() > 1e-18 {
                rows.entry(i).or_default()[k] = v.to_array();
            }
        }
    }
    rows
}

pub fn extend(rt: &mut MorphRuntime, p: &Project, map: &[u32], base: usize) {
    if p.blink_stages.is_empty() {
        return;
    }
    let old = std::mem::take(&mut rt.entries);
    let mut prev = 0;
    for (i, end) in rt.offsets.iter_mut().skip(1).enumerate() {
        let next = *end as usize;
        let start = rt.entries.len();
        rt.entries.extend_from_slice(&old[prev..next]);
        if let Some(&id) = i.checked_sub(base).and_then(|k| map.get(k)) {
            for (&slot, rows) in &p.blink_stages {
                if let Some(row) = rows.get(&(id as usize)) {
                    for (k, &[x, y, z]) in row.iter().enumerate() {
                        if [x, y, z] != [0.; 3] {
                            rt.entries.push([x, y, z, (slot + 64 * (k + 1)) as f32]);
                        }
                    }
                }
            }
        }
        let n = rt.entries.len() - start;
        if n > 0 && prev == next {
            rt.touched_vertices += 1;
        }
        rt.max_entries_per_vertex = rt.max_entries_per_vertex.max(n as u32);
        prev = next;
        *end = rt.entries.len() as u32;
    }
}

pub(super) fn contact_guard<'a>(
    project: &'a Project,
    arcs: &[Vec<usize>; 2],
    band: &'a [usize],
    depth: &'a [usize],
    width: f32,
    timing: &mut [f32],
) -> (Vec<i8>, impl FnMut(&mut [Vec3]) + use<'a>) {
    let p = &project.positions;
    // Assign nearby skin to its topological side, including the rows in front of the rim.
    let mut side = vec![0i8; p.len()];
    for (k, arc) in arcs.iter().enumerate() {
        for &i in &arc[1..arc.len() - 1] {
            side[i] = if k == 0 { 1 } else { -1 };
        }
    }
    for &i in band {
        if depth[i] == 0 {
            continue;
        }
        let mut vote = 0;
        let mut n = 0;
        let mut sum = 0.;
        for &j in &project.edges[i] {
            if depth[j] < depth[i] {
                vote += side[j] as i32;
                sum += timing[j];
                n += 1;
            }
        }
        side[i] = vote.signum() as i8;
        if n > 0 {
            timing[i] = 1. - (1. - sum / n as f32) * (1. - depth[i] as f32 / 12.).max(0.);
        }
    }
    // Test the opposite skin at the same lateral coordinate, including between vertices.
    // Reject distant depths and shared corner edges. Keep the first contact along closure.
    let edges: Vec<_> = band
        .iter()
        .copied()
        .filter(|&i| depth[i] <= 5 && side[i] != 0)
        .flat_map(|i| {
            project.edges[i]
                .iter()
                .copied()
                .filter(move |&j| j > i)
                .map(move |j| (i, j))
        })
        .filter(|&(i, j)| side[i] == side[j] && depth[j] <= 5)
        .collect();
    let mut stopped = vec![None; p.len()];
    let signs = side.clone();
    let constrain = move |frame: &mut [Vec3]| {
        let side = &signs;
        for &i in band {
            if depth[i] > 5 || depth[i] == 0 || side[i] == 0 {
                continue;
            }
            let sign = side[i] as f32;
            if let Some(z) = stopped[i] {
                frame[i].z = z;
                continue;
            }
            let q = p[i] + frame[i];
            let mut limit = frame[i].z;
            for &(a, b) in &edges {
                if side[a] != -side[i] {
                    continue;
                }
                let u = p[a] + frame[a];
                let v = p[b] + frame[b];
                if (u.x - v.x).abs() < 1e-8 {
                    continue;
                }
                let f = (q.x - u.x) / (v.x - u.x);
                if !(0.0..=1.).contains(&f) {
                    continue;
                }
                let hit = u.lerp(v, f);
                if (q.y - hit.y).abs() > width * 0.035
                    || (p[i].z - p[a].lerp(p[b], f).z) * sign <= 0.
                {
                    continue;
                }
                if (q.z - hit.z) * sign < 0. && (hit.z - p[i].z - limit) * sign > 0. {
                    limit = hit.z - p[i].z;
                }
            }
            if limit != frame[i].z {
                frame[i].z = limit;
                stopped[i] = Some(limit);
            }
        }
    };
    (side, constrain)
}
