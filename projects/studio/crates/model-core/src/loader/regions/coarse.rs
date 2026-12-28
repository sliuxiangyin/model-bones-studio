//! SHA rest mesh only. Coarse hints never own vertices or constrain weights.
use super::{BodyMesh, BodyRegion, Evidence, Path, build_adjacency, channels};
use glam::Vec3;

/// Isolated close-up vertex set from the effective body labels: the labelled
/// hand plus a short forearm cuff at the wrist seam so the wrist landmark has
/// adjacent depth to hit. `keep` follows body-mesh vertex order.

/// One hand cut from effective labels for an isolated close-up render.
pub struct HandRegion {
    pub keep: Vec<bool>,
    pub wrist: Vec3,
    pub tip: Vec3,
}

#[derive(Debug)]
pub struct CoarseRegions {
    pub(super) edges: Vec<Vec<u32>>,
    pub(super) votes: Vec<[f32; 8]>,
    pub(super) supported: usize,
    hints: Vec<Option<BodyRegion>>,
    hands: [Option<[Vec3; 2]>; 2],
    height: f32,
}

impl CoarseRegions {
    pub(in crate::loader) fn prepare(path: &Path, mesh: &BodyMesh, signature: u64) -> Self {
        let data = Evidence::load(path, signature, mesh.positions.len()).unwrap_or_else(|err| {
            eprintln!("[regions] {}: {err:#}, using geometry", path.display());
            None
        });
        Self::infer(mesh, data.as_ref())
    }

    /// Use the effective labels for hand capture and pose hints, including on first import.
    pub(in crate::loader) fn from_labels(mesh: &BodyMesh, labels: &[BodyRegion]) -> Self {
        let points = &mesh.positions;
        let edges = build_adjacency(mesh, points.len());
        let (lo, hi) = points
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.z), hi.max(p.z))
            });
        let hands = [true, false].map(|left| {
            let hand = BodyRegion::Hand(left);
            let mut sum = Vec3::ZERO;
            let mut count = 0usize;
            for (i, &region) in labels.iter().enumerate() {
                if region == hand
                    && edges[i]
                        .iter()
                        .any(|&j| labels[j as usize] == BodyRegion::Forearm(left))
                {
                    sum += points[i];
                    count += 1;
                }
            }
            if count == 0 {
                return None;
            }
            let wrist = sum / count as f32;
            let tip = points
                .iter()
                .zip(labels)
                .filter_map(|(&p, &r)| (r == hand).then_some(p))
                .max_by_key(|p| p.distance_squared(wrist).to_bits())?;
            (wrist != tip).then_some([wrist, tip])
        });
        Self {
            edges,
            votes: Vec::new(),
            supported: labels.len(),
            hints: labels.iter().copied().map(Some).collect(),
            hands,
            height: (hi - lo).max(1e-5),
        }
    }

    /// A compact seam can guide a weak pose point, never replace it outright.
    pub fn joint_hint(&self, points: &[Vec3], id: &str, pose: Vec3) -> Option<Vec3> {
        use BodyRegion::*;
        let (joint, side) = id.rsplit_once('_')?;
        let left = match side {
            "l" => true,
            "r" => false,
            _ => return None,
        };
        let (a, b) = match joint {
            "shoulder" => (UpperArm(left), Torso),
            "elbow" => (Forearm(left), UpperArm(left)),
            "wrist" => (Hand(left), Forearm(left)),
            "knee" => (Shin(left), Thigh(left)),
            "ankle" => (Foot(left), Shin(left)),
            _ => return None,
        };
        if points.len() != self.hints.len() || !pose.is_finite() {
            return None;
        }
        let mut seam = Vec::new();
        for (i, &label) in self.hints.iter().enumerate() {
            if label != Some(a) {
                continue;
            }
            for &j in &self.edges[i] {
                let j = j as usize;
                if self.hints[j] == Some(b) {
                    seam.push(points[i].lerp(points[j], 0.5));
                }
            }
        }
        if seam.len() < 6 {
            return None;
        }
        let center = seam.iter().copied().sum::<Vec3>() / seam.len() as f32;
        let radius = seam
            .iter()
            .map(|p| p.distance(center))
            .fold(0.0_f32, f32::max);
        if !center.is_finite()
            || radius < self.height * 0.003
            || radius > self.height * 0.09
            || center.distance(pose) > (radius * 1.5).min(self.height * 0.045)
        {
            return None;
        }
        Some(pose.lerp(center, 0.25))
    }

    fn infer(mesh: &BodyMesh, data: Option<&Evidence>) -> Self {
        let points = &mesh.positions;
        let edges = build_adjacency(mesh, points.len());
        let raw: Vec<_> = data
            .map(|d| d.votes.iter().map(channels).collect())
            .unwrap_or_default();
        let supported = raw.iter().filter(|r| r.iter().sum::<f32>() > 0.).count();
        let mut votes = raw.clone();
        for (row, neighbors) in votes.iter_mut().zip(&edges) {
            for &u in neighbors {
                for (value, x) in row.iter_mut().zip(raw[u as usize]) {
                    *value += x / neighbors.len() as f32;
                }
            }
        }
        let min = points
            .iter()
            .copied()
            .fold(Vec3::splat(f32::INFINITY), Vec3::min);
        let max = points
            .iter()
            .copied()
            .fold(Vec3::splat(f32::NEG_INFINITY), Vec3::max);
        let height = (max.z - min.z).max(1e-5);
        let mid = (min.x + max.x) * 0.5;
        let hands = [true, false].map(|left| distal(points, mid, min.z, height, left));
        let hints = points
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let left = p.x > mid;
                let x = (p.x - mid).abs() / height;
                let z = (p.z - min.z) / height;
                let hand = hands[usize::from(!left)]
                    .is_some_and(|[_, tip]| tip.distance(p) < 0.112 * height);
                hint(votes.get(i), left, x, z, hand)
            })
            .collect();
        Self {
            edges,
            votes,
            supported,
            hints,
            hands,
            height,
        }
    }

    pub fn hand(&self, left: bool) -> Option<[Vec3; 2]> {
        self.hands[usize::from(!left)]
    }

    /// Vertices to draw and fit for one hand alone. Requires a labelled hand
    /// adjoining a labelled forearm; callers keep their geometry fallback when
    /// no such seam exists.
    pub fn hand_region(&self, mesh: &BodyMesh, left: bool) -> Option<HandRegion> {
        use BodyRegion::*;
        let points = &mesh.positions;
        if points.len() != self.hints.len() {
            return None;
        }
        let (hand, forearm) = (Hand(left), Forearm(left));
        let [wrist, tip] = self.hand(left)?;
        let mut keep = vec![false; points.len()];
        let mut cuff = vec![false; points.len()];
        let mut frontier = Vec::new();
        for (i, &hint) in self.hints.iter().enumerate() {
            if hint != Some(hand) {
                continue;
            }
            keep[i] = true;
            for &j in &self.edges[i] {
                let j = j as usize;
                if self.hints[j] == Some(forearm) && !cuff[j] {
                    cuff[j] = true;
                    frontier.push(j as u32);
                }
            }
        }
        if frontier.is_empty() {
            return None;
        }
        // Two rings of forearm vertices, no farther than a fifth of the hand length.
        let cap = 0.22 * wrist.distance(tip);
        for _ in 0..2 {
            let mut next = Vec::new();
            for &i in &frontier {
                for &j in &self.edges[i as usize] {
                    let j = j as usize;
                    if !cuff[j]
                        && self.hints[j] == Some(forearm)
                        && points[j].distance(wrist) <= cap
                    {
                        cuff[j] = true;
                        next.push(j as u32);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        for (visible, cuff) in keep.iter_mut().zip(cuff) {
            *visible |= cuff;
        }
        Some(HandRegion { keep, wrist, tip })
    }

    /// Only rescue grossly misplaced automatic estimates. Manual edits are restored later.
    pub fn recover_anchor(&self, id: &str, current: Vec3) -> Option<Vec3> {
        let (joint, side) = id.rsplit_once('_')?;
        let [wrist, tip] = self.hand(match side {
            "l" => true,
            "r" => false,
            _ => return None,
        })?;
        let target = match joint {
            "wrist" => wrist,
            "hand_tip" => tip,
            _ => return None,
        };
        (target.distance(current) > self.height * 0.065).then_some(target)
    }

    /// Restrict the local volume to a connected surface. Never bridge a gap to the torso.
    pub fn hand_mask(
        &self,
        mesh: &BodyMesh,
        left: bool,
        wrist: Vec3,
        center: Vec3,
    ) -> Option<Vec<bool>> {
        use BodyRegion::*;
        let points = &mesh.positions;
        if points.len() != self.hints.len() {
            return None;
        }
        let axis = (center - wrist).try_normalize()?;
        let mut candidates: Vec<bool> = points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let v = (*p - wrist) / self.height;
                let compatible = match self.hints[i] {
                    Some(Hand(l) | Forearm(l) | UpperArm(l)) => l == left,
                    None => true,
                    _ => false,
                };
                compatible && v.dot(axis) > -0.04 && v.length() < 0.145
            })
            .collect();
        let seed = (0..points.len())
            .filter(|&i| candidates[i] && self.hints[i] == Some(Hand(left)))
            .min_by(|&a, &b| {
                points[a]
                    .distance_squared(center)
                    .total_cmp(&points[b].distance_squared(center))
            })?;
        if points[seed].distance(center) > self.height * 0.05 {
            return None;
        }
        let mut stack = vec![seed];
        let mut keep = vec![false; points.len()];
        while let Some(i) = stack.pop() {
            if !std::mem::take(&mut candidates[i]) {
                continue;
            }
            keep[i] = true;
            stack.extend(self.edges[i].iter().map(|&n| n as usize));
        }
        let mut near = false;
        let mut far = false;
        for (p, &yes) in points.iter().zip(&keep) {
            if yes {
                near |= p.distance(wrist) < 0.035 * self.height;
                far |= (*p - wrist).dot(axis) > 0.06 * self.height;
            }
        }
        (near && far).then_some(keep)
    }
}

// Extended T/A poses only. A wrist estimate needs a supported ring proximal to the tip.
fn distal(points: &[Vec3], mid: f32, floor: f32, height: f32, left: bool) -> Option<[Vec3; 2]> {
    let sign = if left { 1. } else { -1. };
    let tip = points
        .iter()
        .copied()
        .filter(|p| p.z > floor + 0.32 * height)
        .max_by(|a, b| (sign * a.x).total_cmp(&(sign * b.x)))?;
    if (tip.x - mid) * sign < 0.245 * height {
        return None;
    }
    let mut sum = Vec3::ZERO;
    let mut count = 0;
    for &p in points {
        if (0.095..0.115).contains(&(p.distance(tip) / height))
            && (tip.x - p.x) * sign > 0.035 * height
        {
            sum += p;
            count += 1;
        }
    }
    if count < 6 {
        return None;
    }
    let wrist = sum / count as f32;
    (wrist.distance(tip) > 0.075 * height).then_some([wrist, tip])
}

fn hint(row: Option<&[f32; 8]>, left: bool, x: f32, z: f32, hand: bool) -> Option<BodyRegion> {
    use BodyRegion::*;
    if let Some(row) = row {
        let (i, &best) = row.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        if best >= 2. && best > row.iter().sum::<f32>() * 0.55 {
            return Some(
                [
                    Head,
                    UpperArm(left),
                    Forearm(left),
                    Hand(left),
                    Torso,
                    Thigh(left),
                    Shin(left),
                    Foot(left),
                ][i],
            );
        }
    }
    match () {
        _ if hand => Some(Hand(left)),
        _ if x > 0.14 && z > 0.32 => Some(if x > 0.23 {
            Forearm(left)
        } else {
            UpperArm(left)
        }),
        _ if z > 0.86 && x < 0.09 => Some(Head),
        _ if z < 0.45 && x < 0.14 => Some(if z < 0.28 { Shin(left) } else { Thigh(left) }),
        _ if x < 0.09 && (0.5..0.8).contains(&z) => Some(Torso),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn votes_cross_edges_only() {
        let mesh = BodyMesh {
            positions: vec![Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::X],
            triangles: vec![[0, 1, 2]],
        };
        let mut data = Evidence {
            version: 1,
            views: 12,
            vertex_signature: format!("{:016x}", 1),
            votes: vec![[0; 24]; 4],
        };
        data.votes[0][10] = 6;
        data.validate(1, 4).unwrap();
        let c = CoarseRegions::infer(&mesh, Some(&data));
        assert_eq!(c.supported, 1);
        assert_eq!(c.hints[1], Some(BodyRegion::Hand(true)));
        assert_eq!(c.votes[3], [0.; 8]);
        assert!(CoarseRegions::infer(&mesh, None).votes.is_empty());
    }

    #[test]
    fn hand_region_keeps_labelled_hand_and_short_wrist_cuff() {
        use BodyRegion::*;
        let positions = vec![
            Vec3::new(0.00, 0., 0.),
            Vec3::new(0.03, 0., 0.),
            Vec3::new(0.06, 0., 0.),
            Vec3::new(0.10, 0., 0.),
            Vec3::new(0.14, 0.01, 0.),
            Vec3::new(0.18, 0., 0.),
            Vec3::new(-0.10, 0., 0.),
            Vec3::new(-0.14, 0., 0.),
            Vec3::new(0.32, 0., 0.),
        ];
        let labels = [
            Forearm(true),
            Forearm(true),
            Forearm(true),
            Hand(true),
            Hand(true),
            Hand(true),
            Hand(false),
            Hand(false),
            Torso,
        ];
        let mesh = BodyMesh {
            positions,
            triangles: vec![[0, 1, 2], [1, 2, 3], [3, 4, 5], [6, 7, 8]],
        };
        let coarse = CoarseRegions::from_labels(&mesh, &labels);
        let left = coarse.hand_region(&mesh, true).expect("hand label with forearm seam");
        assert_eq!(
            left.keep,
            vec![false, true, true, true, true, true, false, false, false]
        );
        assert!((left.wrist.x - 0.10).abs() < 1e-5);
        assert!((left.tip.x - 0.18).abs() < 1e-5);
        // A side without a forearm seam reports nothing so callers keep their fallback.
        assert!(coarse.hand_region(&mesh, false).is_none());
    }
}
