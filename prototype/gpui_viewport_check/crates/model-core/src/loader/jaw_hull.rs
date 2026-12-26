//! FaceIt 2.3.62 create_facial_hull scale with approximate edge smoothing.
use super::{Vec3, Weights};
#[cfg(test)]
use serde::Deserialize;
use std::collections::BTreeSet;
#[cfg(test)]
use std::path::Path;

#[cfg(test)]
#[derive(Deserialize)]
struct Marks {
    landmarks: Vec<Mark>,
}
#[cfg(test)]
#[derive(Deserialize)]
struct Mark {
    position: [f32; 3],
    index: usize,
    name: String,
    #[serde(default)]
    edited: bool,
    #[serde(default)]
    confirmed: bool,
}

#[cfg(test)]
impl Mark {
    fn eligible(&self, rejected: &BTreeSet<usize>) -> bool {
        !self.edited
            && !self.confirmed
            && rejected.contains(&self.index)
            && (self.name.starts_with("lid_") || self.name.starts_with("canthus_"))
    }
}

#[test]
fn protect_eye_edits() {
    let mut mark = Mark {
        index: 41,
        name: "canthus_outer".into(),
        position: [0.; 3],
        edited: false,
        confirmed: false,
    };
    let rejected = BTreeSet::from([41]);
    assert!(!mark.eligible(&BTreeSet::new()));
    assert!(mark.eligible(&rejected));
    mark.edited = true;
    assert!(!mark.eligible(&rejected));
    mark.edited = false;
    mark.confirmed = true;
    assert!(!mark.eligible(&rejected));
    mark.confirmed = false;
    mark.name = "jaw_hinge".into();
    assert!(!mark.eligible(&rejected));
}

// Keep the hull consistent with fallback endpoints without rewriting annotations.
#[cfg(test)]
fn align_eyes(marks: &mut [Mark], rig_path: &Path) -> anyhow::Result<()> {
    #[derive(Deserialize)]
    struct Drivers {
        entries: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        index: usize,
        head: Vec<String>,
        tail: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Fit {
        rejected_landmarks: Vec<(usize, String)>,
        bones: Vec<super::Bone>,
    }
    let fit: Fit = serde_json::from_slice(&std::fs::read(rig_path)?)?;
    let rejected = fit.rejected_landmarks.into_iter().map(|x| x.0).collect();
    let table = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../assets/faceit/faceit_bone_placement.json");
    let drivers: Drivers = serde_json::from_slice(&std::fs::read(table)?)?;
    for mark in marks.iter_mut().filter(|m| m.eligible(&rejected)) {
        let Some(entry) = drivers.entries.iter().find(|e| e.index == mark.index) else {
            continue;
        };
        let mut values = Vec::new();
        for bone in fit
            .bones
            .iter()
            .filter(|b| b.deform && !b.removed && b.name.starts_with("DEF-lid."))
        {
            if entry.head.contains(&bone.name) {
                values.push(Vec3::from(bone.head));
            }
            if entry.tail.contains(&bone.name) {
                values.push(Vec3::from(bone.tail));
            }
        }
        if !values.is_empty() {
            let point = values.iter().copied().sum::<Vec3>() / values.len() as f32;
            anyhow::ensure!(point.is_finite(), "invalid fitted eye endpoint");
            mark.position = point.to_array();
        }
    }
    Ok(())
}

fn inside(points: &[Vec3], v: &[Vec3]) -> anyhow::Result<Vec<f64>> {
    let eps = points[7].distance(points[8]) * 1e-5;
    anyhow::ensure!(eps > 0., "invalid mouth width");
    classify(points, v, eps)
}

// Avoid adding near-coplanar interior points to Blender's MEDIAN_POINT pivot.
// Translate before evaluating the supporting planes to retain local precision.
pub(super) fn classic_inside(points: &[Vec3], v: &[Vec3]) -> anyhow::Result<Vec<f64>> {
    anyhow::ensure!(points.len() == 72, "经典凸包需要 72 点");
    classify(points, v, 0.)
}

fn classify(points: &[Vec3], v: &[Vec3], eps: f32) -> anyhow::Result<Vec<f64>> {
    let mut planes = vec![];
    let mut hull = BTreeSet::new();
    anyhow::ensure!(
        eps.is_finite() && points.iter().all(|p| p.is_finite()),
        "invalid mouth width or landmarks"
    );
    for (i, &a) in points.iter().enumerate() {
        for j in i + 1..points.len() {
            for k in j + 1..points.len() {
                let Some(mut n) = (points[j] - a).cross(points[k] - a).try_normalize() else {
                    continue;
                };
                let supports = if eps == 0. {
                    let origin = a.as_dvec3();
                    let axis = (points[j].as_dvec3() - origin).cross(points[k].as_dvec3() - origin);
                    let mut side = 0.;
                    let valid = points.iter().enumerate().all(|(id, p)| {
                        if id == i || id == j || id == k {
                            return true;
                        }
                        let d = axis.dot(p.as_dvec3() - origin);
                        if side == 0. {
                            side = d;
                        }
                        side * d >= 0.
                    });
                    if side > 0. {
                        n = -n;
                    }
                    valid && side != 0.
                } else {
                    if points.iter().any(|&p| n.dot(p - a) > eps) {
                        n = -n;
                    }
                    points.iter().all(|&p| n.dot(p - a) <= eps)
                };
                if supports {
                    planes.push((a, n));
                    hull.extend([i, j, k]);
                }
            }
        }
    }
    anyhow::ensure!(
        hull.len() >= 4
            && planes.len() >= 4
            && points
                .iter()
                .any(|&p| planes[0].1.dot(p - planes[0].0).abs() > eps),
        "degenerate face hull"
    );
    let center = hull.iter().map(|&i| points[i]).sum::<Vec3>() / hull.len() as f32;
    Ok(v.iter()
        .map(|&p| {
            let q = center + (p - center) / Vec3::new(2., 1.1, 1.2);
            if planes.iter().all(|&(a, n)| n.dot(q - a) <= eps) {
                1.
            } else {
                0.
            }
        })
        .collect())
}

#[cfg(test)]
pub(super) fn gate(
    path: &Path,
    fitted: Option<&Path>,
    v: &[Vec3],
    f: &[[usize; 3]],
    rows: &mut Weights,
) -> anyhow::Result<()> {
    let mut marks: Marks = serde_json::from_slice(&std::fs::read(path)?)?;
    marks.landmarks.sort_by_key(|m| m.index);
    anyhow::ensure!(
        marks
            .landmarks
            .iter()
            .enumerate()
            .all(|(i, m)| i == m.index),
        "invalid landmark indices"
    );
    if let Some(p) = fitted {
        align_eyes(&mut marks.landmarks, p)?;
    }
    let points: Vec<_> = marks
        .landmarks
        .iter()
        .map(|m| Vec3::from(m.position))
        .collect();
    anyhow::ensure!(points.len() == 72, "requires 72 final landmarks");
    apply(&points, v, f, rows)
}

pub(super) fn apply(
    points: &[Vec3],
    v: &[Vec3],
    f: &[[usize; 3]],
    rows: &mut Weights,
) -> anyhow::Result<()> {
    let mut mask = inside(points, v)?;
    let mut adj = vec![BTreeSet::new(); v.len()];
    for t in f {
        for &i in t {
            for &j in t {
                if i != j {
                    adj[i].insert(j);
                }
            }
        }
    }
    let mut next = mask.clone();
    for _ in 0..10 {
        for (i, ns) in adj.iter().enumerate() {
            if !ns.is_empty() {
                let avg = ns.iter().map(|&j| mask[j]).sum::<f64>() / ns.len() as f64;
                next[i] = 0.5 * (mask[i] + avg);
            }
        }
        std::mem::swap(&mut mask, &mut next);
    }
    for (row, m) in rows.iter_mut().zip(mask) {
        let mut root = 1. - m;
        row.retain_mut(|(name, x)| {
            *x *= m;
            if name == "DEF-face" {
                root += *x;
                false
            } else {
                *x > 0.
            }
        });
        if root > 0. {
            row.push(("DEF-face".into(), root));
        }
        anyhow::ensure!(
            (row.iter().map(|x| x.1).sum::<f64>() - 1.).abs() < 1e-8,
            "invalid hull weights"
        );
    }
    Ok(())
}
