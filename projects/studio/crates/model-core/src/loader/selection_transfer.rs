//! FaceIt NEAREST transfer on evaluated source vertices. Query positions must be
//! transformed into the source object's local frame before looking up weights.
use super::Weights;
use anyhow::Context;
use anyhow::{Result, ensure};
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

/// Linear armature at transfer time. All matrices use column-major storage.
pub struct BindModifier {
    pub source_world: Mat4,
    pub target_world: Mat4,
    pub armature_world: Mat4,
    pub channels: BTreeMap<String, Mat4>,
}

impl BindModifier {
    pub(crate) fn transfer(&self, positions: &[Vec3], weights: &Weights) -> Result<Weights> {
        ensure!(weights.iter().all(|row| !row.is_empty()), "无有效绑定权重");
        self.transfer_lid_groups(positions, weights)
    }

    pub(crate) fn transfer_lid_groups(
        &self,
        positions: &[Vec3],
        weights: &Weights,
    ) -> Result<Weights> {
        let (evaluated, queries) = self.evaluate_source(positions, weights)?;
        #[cfg(test)]
        if std::env::var_os("MBS_AUDIT_BIND").is_some() {
            let path = std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?)
                .join("scratch")
                .join(format!(
                    "{}.{}.279.coords.json",
                    std::env::var("FACEIT_ATTACHMENT_MODEL")?,
                    positions.len()
                ));
            if path.exists() {
                let [a, b]: [Vec<[f32; 3]>; 2] = serde_json::from_slice(&std::fs::read(path)?)?;
                let a: Vec<_> = a.into_iter().map(Vec3::from).collect();
                let b: Vec<_> = b.into_iter().map(Vec3::from).collect();
                let reference = TransferGeometry {
                    evaluated: &a,
                    queries: &b,
                }
                .indices()?;
                let base =
                    std::path::PathBuf::from(std::env::var("FACEIT_SNAPSHOT")?).join("scratch");
                let name = std::env::var("FACEIT_ATTACHMENT_MODEL")?;
                let palette: BTreeMap<String, [[f32; 16]; 2]> =
                    serde_json::from_slice(&std::fs::read(base.join(format!("{name}.lid.json")))?)?;
                let mut replay = Self {
                    channels: self.channels.clone(),
                    ..*self
                };
                for (key, [_, m]) in palette {
                    replay.channels.insert(key, Mat4::from_cols_array(&m));
                }
                let rows: Vec<BTreeMap<String, f64>> = serde_json::from_slice(&std::fs::read(
                    base.join(format!("{name}.{}.smooth.json", positions.len())),
                )?)?;
                let rows: Weights = rows.into_iter().map(|r| r.into_iter().collect()).collect();
                for (label, modifier, w) in [
                    ("channels", &replay, weights),
                    ("weights", self, &rows),
                    ("both", &replay, &rows),
                ] {
                    let (v, _) = modifier.evaluate_source(positions, w)?;
                    let ids = TransferGeometry {
                        evaluated: &v,
                        queries: &b,
                    }
                    .indices()?;
                    eprintln!(
                        "REPLAY {} {label} coords={} indices={}",
                        positions.len(),
                        v.iter().zip(&a).filter(|(x, y)| x != y).count(),
                        ids.iter().zip(&reference).filter(|(x, y)| x != y).count()
                    );
                }
                let actual = TransferGeometry {
                    evaluated: &evaluated,
                    queries: &queries,
                }
                .indices()?;
                let changed: Vec<_> = reference
                    .iter()
                    .zip(&actual)
                    .enumerate()
                    .filter(|(_, (i, j))| i != j)
                    .collect();
                eprintln!(
                    "LID {} source={} query={} indices={} {:?} first {:?} {:?} {:?} {:?}",
                    positions.len(),
                    a.iter().zip(&evaluated).filter(|(x, y)| x != y).count(),
                    b.iter().zip(&queries).filter(|(x, y)| x != y).count(),
                    changed.len(),
                    &changed[..changed.len().min(4)],
                    a[0],
                    evaluated[0],
                    b[0],
                    queries[0]
                );
            }
        }
        #[cfg(test)]
        if std::env::var_os("MBS_ORAL_STAGES_ONLY").is_some()
            && let Ok(prefix) = std::env::var("FACEIT_STAGE_PREFIX")
        {
            let snapshot: BTreeMap<String, Vec<[f32; 3]>> =
                serde_json::from_slice(&std::fs::read(format!("{prefix}-evaluated.json"))?)?;
            if snapshot["source"].len() == positions.len() {
                let a: Vec<_> = snapshot["source"].iter().copied().map(Vec3::from).collect();
                let b: Vec<_> = snapshot["query"].iter().copied().map(Vec3::from).collect();
                let expected: Vec<BTreeMap<String, f64>> =
                    serde_json::from_slice(&std::fs::read(format!("{prefix}-final.json"))?)?;
                let fixture = Self::fixture()?;
                let (c, d) = fixture.evaluate_source(positions, weights)?;
                eprintln!(
                    "world match {} {} {}",
                    self.source_world == fixture.source_world,
                    self.target_world == fixture.target_world,
                    self.armature_world == fixture.armature_world
                );
                for (k, m) in &fixture.channels {
                    eprintln!(
                        "channel {k} delta {:?}",
                        (self.channels[k] - *m).to_cols_array()
                    );
                }
                for (label, source, target) in [
                    ("reference", &a, &b),
                    ("matrix", &c, &d),
                    ("independent", &evaluated, &queries),
                ] {
                    eprintln!(
                        "{label} changed source={} query={}",
                        source.iter().zip(&a).filter(|(x, y)| x != y).count(),
                        target.iter().zip(&b).filter(|(x, y)| x != y).count()
                    );
                    let indices = TransferGeometry {
                        evaluated: source,
                        queries: target,
                    }
                    .indices()?;
                    let mut errors = 0;
                    for (i, &j) in indices.iter().enumerate() {
                        if weights[j].iter().any(|(k, w)| {
                            (expected[i].get(k).copied().unwrap_or_default() - w).abs() > 1e-5
                        }) {
                            if errors < 3 {
                                eprintln!(
                                    "{label} query {i} -> {j} {:?} {:?} ref {:?} {:?}",
                                    source[i], source[j], a[i], a[j]
                                );
                            }
                            errors += 1;
                        }
                    }
                    eprintln!("{label} nearest errors={errors}");
                }
            }
        }
        TransferGeometry {
            evaluated: &evaluated,
            queries: &queries,
        }
        .apply(weights)
    }

    fn evaluate_source(
        &self,
        positions: &[Vec3],
        weights: &Weights,
    ) -> Result<(Vec<Vec3>, Vec<Vec3>)> {
        ensure!(
            positions.len() == weights.len(),
            "转移源顶点与权重数量不一致"
        );
        for m in [self.source_world, self.target_world, self.armature_world] {
            ensure!(
                m.is_finite() && m.determinant().abs() > 0.,
                "无效绑定对象矩阵"
            );
        }
        let inverse = self.source_world.inverse();
        let query = inverse * self.target_world;
        let pre = self.armature_world.inverse() * self.source_world;
        let post = inverse * self.armature_world;
        let mut evaluated = Vec::with_capacity(positions.len());
        let mut queries = Vec::with_capacity(positions.len());
        for (&p, row) in positions.iter().zip(weights) {
            if row.is_empty() {
                evaluated.push(p);
                queries.push(query.transform_point3(p));
                continue;
            }
            let local = pre.transform_point3(p);
            let mut delta = Vec3::ZERO;
            let mut mass = 0f32;
            for (name, w) in row {
                let m = self
                    .channels
                    .get(name)
                    .with_context(|| format!("缺少变形通道 {name}"))?;
                let w = *w as f32;
                ensure!(w.is_finite() && w >= 0., "无效绑定权重");
                delta += (m.transform_point3(local) - local) * w;
                mass += w;
            }
            ensure!(mass.is_finite() && mass > 0., "无有效绑定权重");
            // Blender 5.2 armature_deform.cc: only finalize above contrib_threshold.
            let deformed = if mass > 0.0001 {
                local + delta * mass.recip()
            } else {
                local
            };
            evaluated.push(post.transform_point3(deformed));
            queries.push(query.transform_point3(p));
        }
        Ok((evaluated, queries))
    }
}

pub struct TransferGeometry<'a> {
    pub evaluated: &'a [Vec3],
    pub queries: &'a [Vec3],
}

struct Node {
    lo: Vec3,
    hi: Vec3,
    kind: Kind,
}
enum Kind {
    Point(usize),
    Branch(usize, Box<[Node; 2]>),
}

// Equal coordinates are intentionally partitioned from both ends. The first
// visited leaf wins exact ties, so a stable median sort changes seam weights.
fn partition(ids: &mut [usize], mid: usize, key: impl Fn(usize) -> f32) {
    let (mut lo, mut hi) = (0, ids.len());
    while hi - lo > 3 {
        let mut sample = [key(ids[lo]), key(ids[(lo + hi) / 2]), key(ids[hi - 1])];
        sample.sort_by(f32::total_cmp);
        let pivot = sample[1];
        let (mut i, mut j) = (lo, hi - 1);
        loop {
            while key(ids[i]) < pivot {
                i += 1;
            }
            while key(ids[j]) > pivot {
                j -= 1;
            }
            if i >= j {
                break;
            }
            ids.swap(i, j);
            i += 1;
            j -= 1;
        }
        if i <= mid {
            lo = i;
        } else {
            hi = i;
        }
    }
    ids[lo..hi].sort_by(|&a, &b| key(a).total_cmp(&key(b)));
}

impl Node {
    fn build(v: &[Vec3], ids: &mut [usize]) -> Self {
        let eps = Vec3::splat(f32::EPSILON);
        let lo = ids.iter().fold(Vec3::INFINITY, |p, &i| p.min(v[i])) - eps;
        let hi = ids.iter().fold(Vec3::NEG_INFINITY, |p, &i| p.max(v[i])) + eps;
        let kind = if ids.len() == 1 {
            Kind::Point(ids[0])
        } else {
            let span = hi - lo;
            let axis = (0..3).max_by(|&a, &b| span[a].total_cmp(&span[b])).unwrap();
            let cap = ids.len().next_power_of_two() / 2;
            let mid = cap.min(ids.len() - cap / 2);
            partition(ids, mid, |i| v[i][axis] + f32::EPSILON);
            let (left, right) = ids.split_at_mut(mid);
            Kind::Branch(
                axis,
                Box::new([Self::build(v, left), Self::build(v, right)]),
            )
        };
        Self { lo, hi, kind }
    }
    fn nearest(&self, p: Vec3, best: &mut (usize, f32)) {
        let distance = p.distance_squared(p.clamp(self.lo, self.hi));
        if distance >= best.1 {
            return;
        }
        match &self.kind {
            Kind::Point(i) => *best = (*i, distance),
            Kind::Branch(axis, children) => {
                let first = usize::from(p[*axis] > children[0].hi[*axis]);
                children[first].nearest(p, best);
                children[1 - first].nearest(p, best);
            }
        }
    }
}

impl TransferGeometry<'_> {
    pub(crate) fn apply(&self, weights: &Weights) -> Result<Weights> {
        ensure!(
            weights.len() == self.evaluated.len(),
            "源权重与求值网格不匹配"
        );
        self.indices()?
            .into_iter()
            .map(|j| {
                let row = &weights[j];
                if row.is_empty() {
                    return Ok(Vec::new());
                }
                let sum: f64 = row.iter().map(|(_, w)| w).sum();
                ensure!(
                    sum.is_finite() && sum > 0. && row.iter().all(|(_, w)| *w >= 0.),
                    "无效转移权重 {j}"
                );
                if row.iter().map(|(_, w)| *w as f32).sum::<f32>() <= 0.0001 {
                    return Ok(Vec::new());
                }
                Ok(row.iter().map(|(n, w)| (n.clone(), w / sum)).collect())
            })
            .collect()
    }
    pub fn indices(&self) -> Result<Vec<usize>> {
        ensure!(
            !self.evaluated.is_empty()
                && self
                    .evaluated
                    .iter()
                    .chain(self.queries)
                    .all(|p| p.is_finite()),
            "无效权重转移坐标"
        );
        let mut ids: Vec<_> = (0..self.evaluated.len()).collect();
        let tree = Node::build(self.evaluated, &mut ids);
        self.queries
            .iter()
            .map(|&p| {
                let mut best = (0, f32::INFINITY);
                tree.nearest(p, &mut best);
                ensure!(best.1.is_finite(), "转移距离溢出");
                Ok(best.0)
            })
            .collect()
    }
}

#[cfg(test)]
impl BindModifier {
    pub(crate) fn fixture() -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct Snapshot {
            source: [f32; 16],
            target: [f32; 16],
            arm: [f32; 16],
            channels: BTreeMap<String, [f32; 16]>,
            volume: bool,
            modifiers: Vec<(String, bool)>,
        }
        let prefix = std::env::var("FACEIT_STAGE_PREFIX")?;
        let s: Snapshot =
            serde_json::from_slice(&std::fs::read(format!("{prefix}-modifier.json"))?)?;
        ensure!(
            !s.volume
                && s.modifiers
                    .iter()
                    .filter(|m| m.1)
                    .map(|m| m.0.as_str())
                    .eq(["ARMATURE"]),
            "需要单个线性骨架修改器"
        );
        Ok(Self {
            source_world: Mat4::from_cols_array(&s.source),
            target_world: Mat4::from_cols_array(&s.target),
            armature_world: Mat4::from_cols_array(&s.arm),
            channels: s
                .channels
                .into_iter()
                .map(|(k, m)| (k, Mat4::from_cols_array(&m)))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn modifier_transfers_from_immutable_rows() -> Result<()> {
        let mut m = BindModifier {
            source_world: Mat4::IDENTITY,
            target_world: Mat4::IDENTITY,
            armature_world: Mat4::IDENTITY,
            channels: BTreeMap::from([
                ("a".into(), Mat4::from_translation(Vec3::X)),
                ("b".into(), Mat4::from_translation(-Vec3::X)),
            ]),
        };
        let rows = vec![vec![("a".into(), 2.)], vec![("b".into(), 0.3)]];
        let v = [Vec3::ZERO, Vec3::X];
        assert_eq!(
            m.transfer(&v, &rows)?,
            vec![vec![("b".into(), 1.)], vec![("a".into(), 1.)]]
        );
        m.channels.clear();
        assert!(m.transfer(&v, &rows).is_err());
        Ok(())
    }
    use super::*;
    #[test]
    fn nearest_uses_evaluated_seams() -> Result<()> {
        let v = [Vec3::ZERO, Vec3::Y * 0.000001, Vec3::X, Vec3::Z, Vec3::Z];
        let q = [v[1], v[0], Vec3::X * 1.1];
        assert_eq!(
            TransferGeometry {
                evaluated: &v,
                queries: &q
            }
            .indices()?,
            [1, 0, 2]
        );
        assert!(
            TransferGeometry {
                evaluated: &[],
                queries: &q
            }
            .indices()
            .is_err()
        );
        Ok(())
    }
    #[test]
    #[ignore = "requires tongue source, evaluated mesh and applied rig"]
    fn tongue_source_hits() -> Result<()> {
        use std::{env, fs, path::PathBuf};
        #[derive(serde::Deserialize)]
        struct Input {
            positions: Vec<[f32; 3]>,
            rows: Vec<BTreeMap<String, f64>>,
        }
        #[derive(serde::Deserialize)]
        struct Output {
            source: Vec<[f32; 3]>,
            query: Vec<[f32; 3]>,
        }
        let prefix = env::var("FACEIT_STAGE_PREFIX")?;
        let input: Input = serde_json::from_slice(&fs::read(format!("{prefix}-transfer.json"))?)?;
        let truth: Output = serde_json::from_slice(&fs::read(format!("{prefix}-evaluated.json"))?)?;
        let points = |v: Vec<[f32; 3]>| v.into_iter().map(Vec3::from_array).collect::<Vec<_>>();
        // The transfer snapshot stores world positions of the resized duplicate.
        // The modifier consumes object-local coordinates from the original mesh.
        #[derive(serde::Deserialize)]
        struct Oral {
            objects: Vec<Part>,
        }
        #[derive(serde::Deserialize)]
        struct Part {
            group: String,
            positions: Vec<[f32; 3]>,
        }
        let oral: Oral = serde_json::from_slice(&fs::read(env::var("FACEIT_ORAL_SAMPLE")?)?)?;
        let part = oral
            .objects
            .into_iter()
            .find(|p| p.group == "faceit_tongue")
            .context("缺少舌头")?;
        let positions = points(part.positions);
        let world = BindModifier::fixture()?.source_world;
        ensure!(
            positions
                .iter()
                .map(|&p| world.transform_point3(p))
                .eq(points(input.positions)),
            "源点世界坐标不一致"
        );
        let weights = input
            .rows
            .into_iter()
            .map(|row| row.into_iter().collect())
            .collect();
        let source = points(truth.source);
        let query = points(truth.query);
        let hits = |evaluated: &[Vec3], queries: &[Vec3]| {
            TransferGeometry { evaluated, queries }.indices()
        };
        let expected = hits(&source, &query)?;
        let root = PathBuf::from(&prefix);
        let model = env::var("FACEIT_APPLIED_MODEL")?;
        let fitted = crate::face::rig_fit::PlacedRig::sample_binding(
            root.parent().context("缺少目录")?,
            &model,
        )?
        .2;
        let mut passed = true;
        for (label, modifier) in [("reference", BindModifier::fixture()?), ("fitted", fitted)] {
            let (actual, queries) = modifier.evaluate_source(&positions, &weights)?;
            ensure!(
                actual.len() == source.len() && queries == query,
                "转移空间不匹配"
            );
            let indices = hits(&actual, &queries)?;
            let mismatch: Vec<_> = indices
                .iter()
                .zip(&expected)
                .enumerate()
                .filter(|(_, (i, j))| i != j)
                .collect();
            let peak = actual
                .iter()
                .zip(&source)
                .map(|(a, b)| a.distance(*b))
                .fold(0., f32::max);
            eprintln!(
                "{label} source peak {peak:e} different hits {} first {:?}",
                mismatch.len(),
                mismatch.first()
            );
            passed &= mismatch.is_empty() && peak < 1e-5;
        }
        ensure!(passed, "舌头源点求值或最近邻选择超差");
        Ok(())
    }

    #[test]
    #[ignore = "requires evaluated transfer geometry and reference weights"]
    fn evaluated_transfer() -> Result<()> {
        use std::{env, fs};
        let prefix = env::var("FACEIT_STAGE_PREFIX")?;
        let read = |key: &str| -> Result<serde_json::Value> {
            Ok(serde_json::from_slice(&fs::read(format!(
                "{prefix}-{key}.json"
            ))?)?)
        };
        let inputs = read("evaluated")?;
        let points = |key: &str| -> Result<Vec<Vec3>> {
            Ok(
                serde_json::from_value::<Vec<[f32; 3]>>(inputs[key].clone())?
                    .into_iter()
                    .map(Vec3::from_array)
                    .collect(),
            )
        };
        let map = TransferGeometry {
            evaluated: &points("source")?,
            queries: &points("query")?,
        }
        .indices()?;
        let src = read("transfer")?;
        let dst: serde_json::Value =
            serde_json::from_slice(&fs::read(env::var("FACEIT_ORAL_SAMPLE")?)?)?;
        let tongue = dst["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["group"] == "faceit_tongue")
            .unwrap();
        assert_eq!(map.len(), tongue["weights"].as_array().unwrap().len());
        let mut peak = 0f64;
        for (i, j) in map.iter().enumerate() {
            let row = src["rows"][*j].as_object().unwrap();
            let sum: f64 = row.values().map(|w| w.as_f64().unwrap()).sum();
            let mut mass = 0.;
            for w in tongue["weights"][i].as_array().unwrap() {
                let name = dst["palette"][w["bone"].as_u64().unwrap() as usize]
                    .as_str()
                    .unwrap();
                let actual = row.get(name).and_then(|w| w.as_f64()).unwrap_or_default() / sum;
                mass += actual;
                peak = peak.max((actual - w["weight"].as_f64().unwrap()).abs());
            }
            peak = peak.max((mass - 1.).abs());
        }
        println!("{} transfer rows peak {peak}", map.len());
        ensure!(peak < 1e-5, "转移超差");
        Ok(())
    }
}
