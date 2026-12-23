//! Hand ownership before leg projection and after local face rules.
use super::{BodyMesh, BoneName, DraftSkeleton, Vec3, finger_names, point_segment_distance, ramp};

pub(crate) struct HandRegion {
    // None outside the local surface, 0..1 across the wrist, 1 on the hand.
    pub(crate) blend: Vec<Option<f32>>,
    bones: Vec<usize>,
    palm: usize,
    forearm: Option<usize>,
}

impl HandRegion {
    pub(crate) fn new(
        mesh: &BodyMesh,
        skeleton: &DraftSkeleton,
        adjacency: &[Vec<u32>],
        left: bool,
    ) -> Option<Self> {
        let (hand, arm) = if left {
            (BoneName::HandL, BoneName::ForearmL)
        } else {
            (BoneName::HandR, BoneName::ForearmR)
        };
        let palm = skeleton.bone(hand.as_str()).filter(|b| b.deform)?;
        let wrist = palm.head;
        let length = wrist.distance(palm.tail);
        let axis = (palm.tail - wrist).try_normalize()?;
        let fingers = finger_names(left);
        let mut bones = Vec::new();
        let mut hand_index = None;
        let mut forearm = None;
        let mut reach = length;
        let mut body = Vec::new();
        for (i, bone) in skeleton.bones.iter().filter(|b| b.deform).enumerate() {
            let name = bone.name.as_str();
            if name == hand.as_str() || fingers.contains(&name) {
                if name == hand.as_str() {
                    hand_index = Some(i);
                }
                bones.push(i);
                reach = reach.max(wrist.distance(bone.tail));
            } else if name == arm.as_str() {
                forearm = Some(i);
            } else if name == BoneName::Pelvis.as_str()
                || super::LEGS.iter().flatten().any(|n| n.as_str() == name)
            {
                body.push((bone.head, bone.tail));
            }
        }
        // A hand_tip landmark may end at the knuckles even without finger bones.
        let radius = if bones.len() > 1 {
            reach + length * 0.6
        } else {
            let forearm_length = skeleton
                .bone(arm.as_str())
                .map_or(length, |b| wrist.distance(b.head));
            (length * 1.5).max((forearm_length * 0.85).min(length * 3.))
        };
        let proximal = skeleton.bone(arm.as_str()).map_or(wrist, |b| {
            wrist + (b.head - wrist).clamp_length_max(length * 0.75)
        });
        let direction = (axis + (wrist - proximal).normalize_or_zero())
            .try_normalize()
            .unwrap_or(axis);
        let mut blend: Vec<_> = mesh
            .positions
            .iter()
            .map(|&p| {
                let along = (p - wrist).dot(direction);
                (p.distance_squared(wrist) <= radius * radius && along >= -length).then(|| {
                    if forearm.is_none() {
                        1.
                    } else {
                        ramp(-length * 0.4, length * 0.4, along)
                    }
                })
            })
            .collect();
        // In open space even separate nails and UV islands are safe. In contact,
        // keep the patch tracking the forearm, wrist and palm together. Never
        // bridge the air gap to the thigh by welding spatial neighbours.
        if body
            .iter()
            .any(|&(a, b)| point_segment_distance(wrist, a, b) < radius * 2.)
        {
            separate_contact(
                mesh,
                adjacency,
                &mut blend,
                [proximal, wrist, palm.tail],
                length,
                &body,
            );
        }
        Some(Self {
            blend,
            bones,
            palm: hand_index?,
            forearm,
        })
    }

    pub(super) fn constrain(&self, vertex: usize, row: &mut [f32]) -> bool {
        let Some(fraction) = self.blend[vertex] else {
            if self.bones.len() < row.len() {
                for &i in &self.bones {
                    row[i] = 0.;
                }
            }
            return false;
        };
        if let Some(arm) = self.forearm.filter(|_| fraction < 1.) {
            row.fill(0.);
            row[arm] = 1. - fraction;
            row[self.palm] = fraction;
            return true;
        }
        for (i, w) in row.iter_mut().enumerate() {
            if !self.bones.contains(&i) {
                *w = 0.;
            }
        }
        true
    }
}

fn separate_contact(
    mesh: &BodyMesh,
    adjacency: &[Vec<u32>],
    blend: &mut [Option<f32>],
    anchors: [Vec3; 3],
    length: f32,
    body: &[(Vec3, Vec3)],
) {
    let mut visited = vec![false; blend.len()];
    let mut patches = Vec::new();
    let mut best = (f32::INFINITY, usize::MAX);
    for start in 0..blend.len() {
        if visited[start] || blend[start].is_none() {
            continue;
        }
        let mut patch = vec![start];
        visited[start] = true;
        let mut distances = [f32::INFINITY; 3];
        let mut cursor = 0;
        while cursor < patch.len() {
            let v = patch[cursor];
            cursor += 1;
            for (d, a) in distances.iter_mut().zip(anchors) {
                *d = d.min(mesh.positions[v].distance_squared(a));
            }
            for &n in &adjacency[v] {
                let n = n as usize;
                if !visited[n] && blend[n].is_some() {
                    visited[n] = true;
                    patch.push(n);
                }
            }
        }
        let score = distances.iter().sum();
        if score < best.0 {
            best = (score, patches.len());
        }
        patches.push(patch);
    }
    for (index, patch) in patches.into_iter().enumerate() {
        if index == best.1 && best.0 < 3. * length * length {
            continue;
        }
        // Detached patches near the body are ambiguous: don't turn a leg
        // into a hand simply because a fingertip lies next to it.
        if patch.iter().any(|&v| {
            body.iter()
                .any(|&(a, b)| point_segment_distance(mesh.positions[v], a, b) < 2. * length)
        }) {
            for v in patch {
                blend[v] = None;
            }
        }
    }
}
