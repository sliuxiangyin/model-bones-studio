//! Offline candidate from template DEF motions. No reference frames or SHA pose overlay.
use super::{
    PlacedRig, jaw_calibration as cal,
    jaw_geometry::nearest_five,
    jaw_heat::Weights,
    lip_eight::Correction,
    pose_bake::{PoseTable, ReanchorContext},
};
use anyhow::{Context, Result, ensure};
use glam::{DVec3 as V, Mat4, Vec3};
use std::collections::HashMap;

pub fn annotation_hash(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

type Gains = [[f64; 2]; 3];
const OFF: Gains = [[0.; 2]; 3];

/// Project template motion onto jaw rotation. Keep the remaining non-rigid
/// displacement in the fitted bone frame. This approximates live constraints.
struct Motion {
    follow: f64,
    open: Mat4,
    jaw: Mat4,
    channel: Option<usize>,
    lip: [Mat4; 2],
}
impl Motion {
    fn new(name: &str, head: Vec3, table: &PoseTable, ctx: &ReanchorContext) -> Result<Self> {
        let get = |expression: &str| -> Result<Mat4> {
            let expr = table.expression(expression)?;
            match expr.bones.get(name) {
                Some(d) => ctx.reanchor(name, d),
                None => {
                    ensure!(
                        table.deform_bones.iter().any(|s| s == name),
                        "unknown bone {name}"
                    );
                    Ok(Mat4::IDENTITY)
                }
            }
        };
        let open = get("jawOpen")?;
        let jaw = ctx.reanchor(
            name,
            table
                .expression("jawOpen")?
                .bones
                .get("DEF-jaw")
                .context("missing jaw")?,
        )?;
        let rigid = jaw.transform_point3(head) - head;
        let movement = open.transform_point3(head) - head;
        let follow = if name == "DEF-jaw" || name.starts_with("DEF-chin") {
            1.
        } else if rigid.length_squared() > 1e-14 {
            (movement.dot(rigid) / rigid.length_squared()).clamp(0., 1.) as f64
        } else {
            0.
        };
        let channel = if name.starts_with("DEF-lip.B.") {
            Some(if name.ends_with(".001") { 1 } else { 0 })
        } else if name.starts_with("DEF-lip.T.") && name.ends_with(".001") {
            Some(2)
        } else {
            None
        };
        let lip = if channel.is_some() {
            [get("mouthFunnel")?, get("mouthPucker")?]
        } else {
            [Mat4::IDENTITY; 2]
        };
        Ok(Self {
            follow,
            open,
            jaw,
            channel,
            lip,
        })
    }
}
#[derive(Default)]
struct Vertex {
    follow: f64,
    residual: V,
    lip: [[V; 2]; 3],
}
impl Vertex {
    fn add(&mut self, p: Vec3, m: &Motion, w: f64) {
        let displacement = |matrix: Mat4| {
            ((matrix - Mat4::IDENTITY) * p.extend(1.))
                .truncate()
                .as_dvec3()
        };
        self.follow += m.follow * w;
        self.residual += (displacement(m.open) - displacement(m.jaw) * m.follow) * w;
        if let Some(i) = m.channel {
            for j in 0..2 {
                self.lip[i][j] += displacement(m.lip[j]) * w;
            }
        }
    }
}

/// Redistribute only the two lower-lip groups, conserving their total weight.
fn band(weights: &mut Weights, v: &[V], mid: V, width: f64, sides: [V; 2]) -> Result<()> {
    let spans = [mid.x - sides[1].x, sides[0].x - mid.x].map(|x| x / width);
    ensure!(
        spans.iter().all(|&x| x > 0.1 && x < 0.48),
        "invalid side spans {spans:?}"
    );
    let names = ["DEF-lip.B.L", "DEF-lip.B.R"];
    for (row, p) in weights.iter_mut().zip(v) {
        let x = (p.x - mid.x) / width;
        let half = spans[usize::from(x >= 0.)];
        if x.abs() >= half + 0.08 {
            continue;
        }
        let [left, right] = names.map(|k| row.iter().find(|(n, _)| n == k).map_or(0., |r| r.1));
        let mass = left + right;
        if mass < 0.001 {
            continue;
        }
        let a = (0.5 + x / (2. * half)).clamp(0., 1.);
        let fade = ((half + 0.08 - x.abs()) / 0.08).clamp(0., 1.);
        let l = (fade * a * a * (3. - 2. * a) * mass + (1. - fade) * left).clamp(0., mass);
        row.retain(|(n, _)| !names.contains(&n.as_str()));
        row.extend(
            names
                .into_iter()
                .zip([l, mass - l])
                .map(|(k, w)| (k.to_owned(), w)),
        );
    }
    Ok(())
}

pub struct Sampler<'a> {
    rest: &'a [V],
    vertices: Vec<Vertex>,
    angle: f64,
    ids: [[usize; 5]; 2],
}
impl<'a> Sampler<'a> {
    pub fn build(
        rest: &'a [V],
        weights: &Weights,
        rig: &PlacedRig,
        ctx: &ReanchorContext,
        table: &PoseTable,
        marks: cal::Landmarks,
    ) -> Result<Self> {
        ensure!(
            rest.len() >= 5 && rest.len() == weights.len() && rest.iter().all(|p| p.is_finite()),
            "invalid weighted shell"
        );
        marks.width()?;
        let mut motions = HashMap::new();
        let mut vertices = Vec::with_capacity(rest.len());
        for (p, row) in rest.iter().zip(weights) {
            let mut vertex = Vertex::default();
            let mut total = 0.;
            for (name, w) in row {
                ensure!(
                    w.is_finite() && *w >= 0.,
                    "invalid weight {name}={w} at {p:?}"
                );
                total += w;
                if !motions.contains_key(name) {
                    let head = rig
                        .bone(name)
                        .with_context(|| format!("missing {name}"))?
                        .head;
                    motions.insert(name.clone(), Motion::new(name, head.into(), table, ctx)?);
                }
                vertex.add(p.as_vec3(), &motions[name], *w);
            }
            ensure!((total - 1_f64).abs() < 1e-4, "weight sum {total}");
            vertices.push(vertex);
        }
        Ok(Self {
            rest,
            vertices,
            angle: table.jaw_open_angle()? as f64,
            ids: [marks.upper, marks.lower].map(|p| nearest_five(rest, p)),
        })
    }
    fn sample(&self, pivot: V, t: f64, gains: Gains) -> Result<Vec<V>> {
        let transform = cal::jaw_transform(pivot, self.angle, t)?;
        let mut result = Vec::with_capacity(self.rest.len());
        for (&p, v) in self.rest.iter().zip(&self.vertices) {
            let mut d = (transform.transform_point3(p) - p) * v.follow + v.residual * t;
            if gains != OFF {
                for (pair, g) in v.lip.iter().zip(gains) {
                    d += pair[0] * g[0] + pair[1] * g[1];
                }
            }
            ensure!(d.is_finite(), "invalid pose");
            result.push(d);
        }
        Ok(result)
    }
    fn gap(&self, d: &[V]) -> f64 {
        let [a, b] = self
            .ids
            .map(|ids| ids.map(|i| d[i].z).iter().sum::<f64>() / 5.);
        a - b
    }
    fn factors(&self, marks: cal::Landmarks, pivot: V, goal: f64) -> Result<[f64; 3]> {
        cal::solve(marks, pivot, self.angle, goal, |t| {
            // The opening probe reads only the five nearest vertices on each lip.
            let transform = cal::jaw_transform(pivot, self.angle, t)?;
            let [upper, lower] = self.ids.map(|ids| {
                ids.into_iter()
                    .map(|i| {
                        let p = self.rest[i];
                        let v = &self.vertices[i];
                        ((transform.transform_point3(p) - p) * v.follow + v.residual * t).z
                    })
                    .sum::<f64>()
                    / 5.
            });
            let gap = upper - lower;
            ensure!(gap.is_finite(), "invalid opening probe");
            Ok(gap)
        })
    }
}

pub struct Batch {
    pub original: Vec<V>,
    pub grid: [V; 9],
    pub candidates: Vec<Vec<V>>,
    pub choice: usize,
    pub pivot: V,
    pub levels: Vec<Level>,
}
pub struct Level {
    pub percent: u16,
    pub factors: [f64; 3],
    pub poses: Vec<Vec<V>>,
}
pub struct Inputs<'a> {
    pub rest: &'a [V],
    pub faces: &'a [[usize; 3]],
    pub points: &'a [V],
    pub sides: [V; 2],
    pub depth: f64,
    pub rig: &'a PlacedRig,
    pub context: &'a ReanchorContext,
    pub table: &'a PoseTable,
}
impl Inputs<'_> {
    pub fn generate(&self, mut weights: Weights) -> Result<Batch> {
        let p = self.points;
        ensure!(
            p.len() == 72 && p.iter().all(|v| v.is_finite()),
            "expected 72 landmarks"
        );
        let marks = cal::Landmarks {
            chin: p[0],
            lower: p[6],
            corners: [p[7], p[8]],
            upper: p[9],
        };
        let build = |weights: &Weights| {
            Sampler::build(
                self.rest,
                weights,
                self.rig,
                self.context,
                self.table,
                marks,
            )
        };
        let raw = build(&weights)?;
        let hinges = [p[24], p[25]];
        let center = (p[24] + p[25]) * 0.5;
        let original = raw.sample(center, 1., OFF)?;
        let goal = raw.gap(&original);
        let grid = cal::grid(self.rest, marks, hinges, self.depth)?;
        let baseline = V::new(center.x, self.depth, center.z);
        let candidate = |pivot| {
            let t = raw.factors(marks, pivot, goal)?[2];
            raw.sample(pivot, t, OFF)
        };
        let base = candidate(baseline).context("baseline pivot")?;
        let candidates = grid
            .iter()
            .enumerate()
            .map(|(i, &pivot)| candidate(pivot).with_context(|| format!("pivot {}", i + 1)))
            .collect::<Result<Vec<_>>>()?;
        let choice = cal::select(self.rest, self.faces, marks, &base, &candidates)?.unwrap_or(0);
        let pivot = if choice == 0 {
            baseline
        } else {
            grid[choice - 1]
        };
        band(
            &mut weights,
            self.rest,
            marks.lower,
            marks.width()?,
            self.sides,
        )?;
        let lips = build(&weights)?;
        let correction = Correction::for_editor(
            self.rest,
            self.faces,
            [
                p[7],
                p[10],
                p[9],
                p[11],
                p[8],
                self.sides[0],
                p[6],
                self.sides[1],
            ],
        )?;
        let mut levels = Vec::new();
        for percent in [100, 120, 140, 160] {
            let limits = raw
                .factors(marks, pivot, goal * percent as f64 / 100.)
                .with_context(|| format!("{percent}% pivot {choice}"))?;
            let mut poses = Vec::new();
            let mut factors = [0.; 3];
            for (i, t) in limits.into_iter().enumerate() {
                let target = correction.opening(&raw.sample(pivot, t, OFF)?)?;
                let mut last = None;
                factors[i] = cal::match_lips(i + 1, 1., target, |factor, gains| {
                    let d = lips.sample(pivot, factor, gains)?;
                    let gap = correction.opening(&d)?;
                    last = Some((factor, d));
                    Ok(gap)
                })
                .with_context(|| format!("lip match {percent}% step {}", i + 1))?;
                let (factor, d) = last.context("missing lip sample")?;
                ensure!(factor == factors[i], "unsampled factor");
                poses.push(
                    correction
                        .correct_rebuild(&d)
                        .with_context(|| format!("eight {percent}% step {}", i + 1))?,
                );
            }
            levels.push(Level {
                percent,
                factors,
                poses,
            });
        }
        Ok(Batch {
            original,
            grid,
            candidates,
            choice,
            pivot,
            levels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_band_preserves_mass() {
        let mut rows = vec![vec![("DEF-lip.B.R".into(), 0.8), ("DEF-face".into(), 0.2)]];
        band(
            &mut rows,
            &[V::ZERO],
            V::ZERO,
            1.,
            [V::X * 0.25, -V::X * 0.25],
        )
        .unwrap();
        assert_eq!(rows[0][1].1, 0.4);
        assert_eq!(rows[0][2].1, 0.4);
        assert_eq!(rows[0][0].1, 0.2);
    }
}
