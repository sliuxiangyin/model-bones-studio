//! Eight-point V1.0 correction on an already posed, welded outer shell.
//! Distances are in resting mouth widths. All calculations use f64 until export.
use super::jaw_geometry::{edges, nearest_five};
use anyhow::{Context, Result, ensure};
use glam::DVec3 as V;

pub const ORDER: [usize; 8] = [7, 10, 9, 11, 8, 72, 6, 73];
type Face = [usize; 3];
struct Anchor(Face, [f64; 3]);
impl Anchor {
    fn project(p: V, v: &[V], faces: &[Face], tolerance: f64) -> Result<Self> {
        let mut best = tolerance;
        let mut anchor = None;
        for &f in faces {
            let [a, b, c] = f.map(|i| v[i]);
            let n = (b - a).cross(c - a);
            let sq = n.length_squared();
            if sq <= 1e-20 {
                continue;
            }
            let u = [
                (b - p).cross(c - p),
                (c - p).cross(a - p),
                (a - p).cross(b - p),
            ]
            .map(|x| x.dot(n) / sq);
            if u.iter().any(|&x| x < -1e-6) {
                continue;
            }
            let err = (a * u[0] + b * u[1] + c * u[2]).distance(p);
            if err < best {
                best = err;
                anchor = Some(Self(f, u));
            }
        }
        anchor.context("lip landmark off surface")
    }
    fn track(&self, q: &[V]) -> V {
        (0..3).map(|i| q[self.0[i]] * self.1[i]).sum()
    }
}

pub struct Correction {
    rest: Vec<V>,
    width: f64,
    faces: Vec<Face>,
    edges: Vec<[usize; 2]>,
    anchors: Vec<Anchor>,
    corners: [Vec<usize>; 2],
}
fn smooth(x: f64) -> f64 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn kernel(a: V, b: V) -> f64 {
    (-0.5 * (((a.x - b.x) / 0.19).powi(2) + ((a.z - b.z) / 0.17).powi(2))).exp()
}
// Gaussian Gram matrix with the frozen diagonal regularizer. Cholesky solve.
fn coefficients(p: &[V; 12], mut d: [f64; 12]) -> Result<[f64; 12]> {
    let mut l = [[0.; 12]; 12];
    for i in 0..12 {
        for j in 0..=i {
            let x = kernel(p[i], p[j]) - (0..j).map(|k| l[i][k] * l[j][k]).sum::<f64>();
            if i == j {
                ensure!(x + 0.04 > 0., "invalid RBF matrix");
                l[i][i] = (x + 0.04).sqrt();
            } else {
                l[i][j] = x / l[j][j];
            }
        }
        d[i] = (d[i] - (0..i).map(|j| l[i][j] * d[j]).sum::<f64>()) / l[i][i];
    }
    for i in (0..12).rev() {
        d[i] = (d[i] - (i + 1..12).map(|j| l[j][i] * d[j]).sum::<f64>()) / l[i][i];
    }
    Ok(d)
}
impl Correction {
    /// `marks` must be in ORDER, with side points belonging to the current shell.
    pub fn new(vertices: &[V], faces: &[Face], marks: [V; 8]) -> Result<Self> {
        Self::with_tolerance(vertices, faces, marks, 0.001)
    }

    /// Editor points may sit just above the skin after a drag. Only the tracking
    /// anchor is projected, never the saved landmark or the fitted rig.
    pub(super) fn for_editor(vertices: &[V], faces: &[Face], marks: [V; 8]) -> Result<Self> {
        Self::with_tolerance(vertices, faces, marks, 0.01)
    }

    fn with_tolerance(
        vertices: &[V],
        faces: &[Face],
        marks: [V; 8],
        tolerance: f64,
    ) -> Result<Self> {
        let width = marks[0].distance(marks[4]);
        let mid = (marks[0] + marks[4]) * 0.5;
        ensure!(
            width.is_finite()
                && width > 1e-10
                && vertices.len() >= 5
                && vertices.iter().chain(&marks).all(|p| p.is_finite()),
            "invalid lip inputs"
        );
        let rest: Vec<_> = vertices.iter().map(|&p| (p - mid) / width).collect();
        let edges = edges(&rest, faces, |p, _| {
            p.x.abs() < 0.47 && p.z.abs() < 0.22 && p.y < 0.01
        })?;
        let h = marks.map(|x| (x - mid) / width);
        let anchors = h
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                Anchor::project(p, &rest, faces, tolerance)
                    .with_context(|| format!("嘴部标注 {} 离开网格表面，请重新贴合", ORDER[i]))
            })
            .collect::<Result<_>>()?;
        let corners = [0, 4].map(|k| nearest_five(&rest, h[k]).to_vec());
        Ok(Self {
            rest,
            width,
            faces: faces.to_vec(),
            edges,
            anchors,
            corners,
        })
    }
    fn sections(&self, q: &[V], minimum: f64) -> Result<[[V; 2]; 9]> {
        self.cuts(q, [18, 47, 48, 49, 50, 51, 52, 53, 82], minimum)
    }

    /// Match the seven central sections even during near-closed bisection probes.
    pub fn opening(&self, delta: &[V]) -> Result<f64> {
        ensure!(delta.len() == self.rest.len(), "invalid pose length");
        let q: Vec<_> = self
            .rest
            .iter()
            .zip(delta)
            .map(|(&p, &d)| p + d / self.width)
            .collect();
        let cuts = self.cuts(&q, [47, 48, 49, 50, 51, 52, 53], 0.)?;
        Ok(cuts.iter().map(|[a, b]| b.z - a.z).sum::<f64>() / 7.)
    }

    fn cuts<const N: usize>(
        &self,
        q: &[V],
        indices: [usize; N],
        minimum: f64,
    ) -> Result<[[V; 2]; N]> {
        let [left, right] = self
            .corners
            .each_ref()
            .map(|ids| ids.iter().map(|&i| q[i].x).sum::<f64>() / 5.);
        let mut result = [[V::ZERO; 2]; N];
        let mut cuts = Vec::new();
        for (i, j) in indices.into_iter().enumerate() {
            let x = left + (right - left) * j as f64 / 100.;
            cuts.clear();
            for &[a, b] in &self.edges {
                let (a, b) = (q[a], q[b]);
                if (a.x > x) != (b.x > x) {
                    cuts.push(a + (b - a) * ((x - a.x) / (b.x - a.x)));
                }
            }
            cuts.sort_by(|a, b| a.z.total_cmp(&b.z));
            let mut largest = minimum;
            for pair in cuts.windows(2) {
                let gap = pair[1].z - pair[0].z;
                if gap > largest {
                    largest = gap;
                    result[i] = [pair[0], pair[1]];
                }
            }
            ensure!(largest > minimum, "no open lip section at {j}");
        }
        Ok(result)
    }
    /// Input and output are displacements, not absolute coordinates. Only open key poses are corrected.
    pub fn correct(&self, delta: &[V]) -> Result<Vec<V>> {
        self.correct_with_minimum(delta, 0.06)
    }

    /// Multi-model rebuild uses the smaller slit threshold from lip_eight.py.
    pub(super) fn correct_rebuild(&self, delta: &[V]) -> Result<Vec<V>> {
        self.correct_with_minimum(delta, 0.01)
    }

    fn correct_with_minimum(&self, delta: &[V], minimum: f64) -> Result<Vec<V>> {
        ensure!(
            delta.len() == self.rest.len() && delta.iter().all(|p| p.is_finite()),
            "invalid pose"
        );
        let q: Vec<_> = self
            .rest
            .iter()
            .zip(delta)
            .map(|(&p, &d)| p + d / self.width)
            .collect();
        let s = self.sections(&q, minimum)?;
        let (cz, gap) = center(&s);
        let a: [V; 8] = std::array::from_fn(|i| self.anchors[i].track(&q));
        let half = (a[4].x - a[0].x) * 0.5;
        let cx = (a[4].x + a[0].x) * 0.5;
        ensure!(half.abs() > 1e-8, "collapsed lip corners");
        let (xy, coef) = fit(a, &s, cx, half, cz, gap)?;
        let strength = smooth((gap - 0.08) / 0.51);
        let mut out = q.clone();
        for (i, p) in out.iter_mut().enumerate() {
            let u = (p.x - cx) / half;
            let v = self.rest[i];
            let mask = (1. - smooth((v.y - 0.02) / 0.34))
                * (1. - smooth((v.z.abs() - 0.21) / 0.41))
                * (1. - smooth((u.abs() - 0.96) / 0.9));
            if mask == 0. {
                continue;
            }
            let corner = a[0].z + (a[4].z - a[0].z) * ((u + 1.) * 0.5).clamp(0., 1.);
            let pinch =
                (-0.5 * ((p.z - corner) / 0.14).powi(2)).exp() * smooth((u.abs() - 0.45) / 0.5);
            let dz = (0..12).map(|k| kernel(*p, xy[k]) * coef[k]).sum::<f64>();
            p.x -= (0.21 + 0.055 * pinch) * half * u.clamp(-1., 1.) * strength * mask;
            p.z += dz * strength * mask * smooth((u.abs() - 0.08) / 0.38);
        }
        ensure!(out.iter().all(|p| p.is_finite()), "invalid corrected pose");
        ensure!(
            (center(&self.sections(&out, minimum)?).1 - gap).abs() < 0.001,
            "central lip gap changed"
        );
        for &[i, j, k] in &self.faces {
            let normal = |v: &[V]| (v[j] - v[i]).cross(v[k] - v[i]);
            let before = normal(&q);
            ensure!(
                before.length() <= 1e-7 || before.dot(normal(&out)) > 0.,
                "inverted triangle {i}/{j}/{k}"
            );
        }
        Ok(out
            .iter()
            .zip(&self.rest)
            .map(|(&p, &v)| (p - v) * self.width)
            .collect())
    }
}
fn center(s: &[[V; 2]; 9]) -> (f64, f64) {
    let [low, top] = [0, 1].map(|k| s[1..8].iter().map(|row| row[k].z).sum::<f64>() / 7.);
    ((low + top) * 0.5, top - low)
}
fn fit(
    a: [V; 8],
    s: &[[V; 2]; 9],
    cx: f64,
    half: f64,
    cz: f64,
    gap: f64,
) -> Result<([V; 12], [f64; 12])> {
    let mut xy = [V::ZERO; 12];
    xy[..8].copy_from_slice(&a);
    let mut d = [0.; 12];
    for i in [0, 4] {
        d[i] = (cz + 0.04 * gap - a[i].z) * 0.6;
    }
    for (i, j) in [(1, 2), (3, 2), (5, 6), (7, 6)] {
        let r = ((a[i].x - cx) / half).abs().min(0.95);
        d[i] = (cz + (a[j].z - cz) * (1. - r * r).sqrt() - a[i].z) * 0.6;
    }
    for (offset, p) in [s[0][0], s[0][1], s[8][0], s[8][1]].into_iter().enumerate() {
        let r = (p.x - cx) / half;
        let h = 0.5 * gap * (1. - (r / 0.91).powi(2)).max(0.).sqrt();
        let goal = if offset % 2 == 0 {
            (cz - h).max(p.z + 0.049 * gap)
        } else {
            cz + h
        };
        xy[8 + offset] = p;
        d[8 + offset] = 0.72 * (goal - p.z);
    }
    Ok((xy, coefficients(&xy, d)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regularized_fit_handles_coincident_anchors() {
        let p = [V::ZERO; 12];
        let d = std::array::from_fn(|i| i as f64 * 0.001);
        let c = coefficients(&p, d).unwrap();
        for i in 0..12 {
            assert!((c.iter().sum::<f64>() + 0.04 * c[i] - d[i]).abs() < 1e-12);
        }
    }
    #[test]
    fn projection_tracks_barycentric_displacement() {
        let mut v = [V::ZERO, V::X, V::Y];
        let p = V::new(0.25, 0.5, 0.);
        let a = Anchor::project(p, &v, &[[0, 1, 2]], 0.001).unwrap();
        v[2].z = 0.2;
        assert!(a.track(&v).distance(p + V::Z * 0.1) < 1e-12);
        assert!(Anchor::project(-V::X, &v, &[[0, 1, 2]], 0.001).is_err());
    }
    #[test]
    fn rejects_degenerate_or_invalid_shell() {
        let mut marks = [V::ZERO; 8];
        assert!(Correction::new(&[V::ZERO; 5], &[], marks).is_err());
        marks[4] = V::X;
        assert!(Correction::new(&[V::ZERO; 5], &[[0, 1, 5]], marks).is_err());
    }
}
