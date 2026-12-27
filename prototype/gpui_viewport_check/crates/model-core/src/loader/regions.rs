//! Bind-space ownership. No weight rows enter classification. BodyPix sides are
//! pooled before the calibrated skeleton resolves anatomical left and right.
use super::{BodyMesh, BoneName, DraftSkeleton, SkinWeights, weights::write_influences};
use crate::skinning::{build_adjacency, point_segment_distance};
mod coarse;
mod wrist;
use anyhow::{Result, ensure};
pub use coarse::{CoarseRegions, HandRegion};
use std::path::Path;

#[derive(serde::Deserialize)]
struct Evidence {
    version: u8,
    vertex_signature: String,
    views: u8,
    votes: Vec<[u8; 24]>,
}

impl Evidence {
    fn validate(&self, signature: u64, n: usize) -> Result<()> {
        ensure!(
            self.version == 1 && self.views == 12,
            "expected BodyPix v1 / 12 views"
        );
        ensure!(
            self.vertex_signature == format!("{signature:016x}") && self.votes.len() == n,
            "body mesh changed"
        );
        ensure!(
            self.votes
                .iter()
                .all(|v| v.iter().map(|&x| u16::from(x)).sum::<u16>() <= u16::from(self.views)),
            "more votes than views"
        );
        Ok(())
    }
    fn load(path: &Path, signature: u64, n: usize) -> Result<Option<Self>> {
        let path = crate::project::data_path(
            path,
            crate::project::Group::Annotations,
            crate::project::files::BODY_REGIONS,
        )?;
        if !path.try_exists()? {
            return Ok(None);
        }
        let file = std::fs::File::open(path)?;
        ensure!(
            file.metadata()?.len() <= 4096 + 128 * n as u64,
            "oversized region data"
        );
        let data: Self = serde_json::from_reader(std::io::BufReader::new(file))?;
        data.validate(signature, n)?;
        Ok(Some(data))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
/// Limb variants store anatomical laterality (true = left).
pub enum BodyRegion {
    Head,
    Torso,
    Pelvis,
    UpperArm(bool),
    Forearm(bool),
    Hand(bool),
    Thigh(bool),
    Shin(bool),
    Foot(bool),
}
use BodyRegion::*;

impl BodyRegion {
    /// Inspector order. The corresponding bit is shared by rendering and painting.
    pub const ROWS: [(Self, &'static str); 15] = [
        (Head, "头部"),
        (Torso, "躯干"),
        (Pelvis, "骨盆"),
        (UpperArm(true), "左上臂"),
        (Forearm(true), "左前臂"),
        (Hand(true), "左手"),
        (UpperArm(false), "右上臂"),
        (Forearm(false), "右前臂"),
        (Hand(false), "右手"),
        (Thigh(true), "左大腿"),
        (Shin(true), "左小腿"),
        (Foot(true), "左脚"),
        (Thigh(false), "右大腿"),
        (Shin(false), "右小腿"),
        (Foot(false), "右脚"),
    ];

    pub fn bit(self) -> u32 {
        1 << Self::ROWS
            .iter()
            .position(|&(region, _)| region == self)
            .expect("registered body region")
    }

    fn of(b: BoneName) -> Self {
        use BoneName as B;
        let left = b.as_str().ends_with("_l");
        match b {
            B::UpperArmL | B::UpperArmR => UpperArm(left),
            B::ForearmL | B::ForearmR => Forearm(left),
            B::HandL | B::HandR => Hand(left),
            b if b.is_finger() => Hand(left),
            B::Pelvis => Pelvis,
            B::ThighL | B::ThighR => Thigh(left),
            B::ShinL | B::ShinR => Shin(left),
            B::FootL | B::FootR | B::ToeL | B::ToeR => Foot(left),
            B::Head
            | B::Jaw
            | B::BrowL
            | B::BrowR
            | B::EyeL
            | B::EyeR
            | B::LidUpperL
            | B::LidUpperR => Head,
            _ => Torso,
        }
    }
    fn channel(self) -> usize {
        match self {
            Head => 0,
            UpperArm(_) => 1,
            Forearm(_) => 2,
            Hand(_) => 3,
            Torso | Pelvis => 4,
            Thigh(_) => 5,
            Shin(_) => 6,
            Foot(_) => 7,
        }
    }
    fn arm(self) -> Option<bool> {
        match self {
            UpperArm(l) | Forearm(l) | Hand(l) => Some(l),
            _ => None,
        }
    }
    // Allow elbow, shoulder and wrist transitions. Preserve existing face,
    // finger and leg solvers' finer constraints within their own domains.
    fn allows(self, source: Self) -> bool {
        match (self, source) {
            (Hand(a) | Forearm(a) | UpperArm(a), Hand(b) | Forearm(b) | UpperArm(b)) => a == b,
            (UpperArm(_), Torso) | (Torso, UpperArm(_)) => true,
            (r, s) => r.arm().is_none() && s.arm().is_none(),
        }
    }
}

fn channels(row: &[u8; 24]) -> [f32; 8] {
    let mut out = [0.; 8];
    for (i, &count) in row.iter().enumerate() {
        let bin = match i {
            0..=1 => 0,
            2..=5 => 1,
            6..=9 => 2,
            10..=11 => 3,
            12..=13 => 4,
            14..=17 => 5,
            18..=21 => 6,
            _ => 7,
        };
        out[bin] += count as f32;
    }
    out
}

#[derive(Debug, Hash, Default)]
pub struct BodyRegionMap {
    pub labels: Vec<BodyRegion>,
    pub bodypix: bool,
    pub supported: usize,
    fallback: Vec<u16>,
}

impl BodyRegionMap {
    // Manual labels stay fixed. Only the emergency influence slot depends on the current rig.
    pub(super) fn from_labels(
        labels: Vec<BodyRegion>,
        mesh: &BodyMesh,
        rig: &DraftSkeleton,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(
            labels.len() == mesh.positions.len(),
            "分区与身体顶点数量不符"
        );
        let mut slots = std::collections::HashMap::new();
        for (i, bone) in rig.bones.iter().filter(|b| b.deform).enumerate() {
            let Some(id) = bone.name_id() else { continue };
            if id.is_finger() || matches!(id, BoneName::Jaw | BoneName::BrowL | BoneName::BrowR) {
                continue;
            }
            slots
                .entry(BodyRegion::of(id))
                .or_insert_with(Vec::new)
                .push((i as u16, bone.head, bone.tail));
        }
        let mut fallback = Vec::with_capacity(labels.len());
        for (region, &point) in labels.iter().zip(&mesh.positions) {
            let slot = slots.get(region).and_then(|bones| {
                bones
                    .iter()
                    .min_by_key(|(_, a, b)| point_segment_distance(point, *a, *b).to_bits())
            });
            fallback.push(
                slot.ok_or_else(|| anyhow::anyhow!("分区 {region:?} 缺少变形骨"))?
                    .0,
            );
        }
        Ok(Self {
            labels,
            fallback,
            ..Default::default()
        })
    }
    pub(super) fn detect(coarse: &CoarseRegions, mesh: &BodyMesh, rig: &DraftSkeleton) -> Self {
        let adjacency = &coarse.edges;
        let mut map = Self {
            bodypix: !coarse.votes.is_empty(),
            supported: coarse.supported,
            ..Self::default()
        };
        let segments: Vec<_> = rig
            .bones
            .iter()
            .filter(|b| b.deform)
            .enumerate()
            .filter_map(|(i, b)| {
                let id = b.name_id()?;
                if id.is_finger() || matches!(id, BoneName::Jaw | BoneName::BrowL | BoneName::BrowR)
                {
                    return None;
                }
                Some((i as u16, BodyRegion::of(id), b.head, b.tail))
            })
            .collect();
        for (v, &point) in mesh.positions.iter().enumerate() {
            let evidence = coarse.votes.get(v).copied().unwrap_or_default();
            let denom = evidence.iter().sum::<f32>().max(4.);
            let mut best = f32::INFINITY;
            let mut owner = (Torso, 0);
            for &(slot, region, head, tail) in &segments {
                let dist = point_segment_distance(point, head, tail) / rig.character_height;
                // A distant limb cannot win on a single mislabeled side view.
                let bonus = 0.045 * evidence[region.channel()] / denom;
                let score = dist - bonus;
                if score < best {
                    best = score;
                    owner = (region, slot);
                }
            }
            map.labels.push(owner.0);
            map.fallback.push(owner.1);
        }
        wrist::refine(&mut map, mesh, &adjacency, &segments);
        map
    }

    pub(super) fn constrain(&self, weights: &mut SkinWeights) {
        let classes: Vec<_> = weights
            .palette
            .iter()
            .map(|name| BoneName::parse(name).map(BodyRegion::of))
            .collect();
        for ((row, &region), &fallback) in weights
            .per_vertex
            .iter_mut()
            .zip(&self.labels)
            .zip(&self.fallback)
        {
            let keep = |i: &crate::skinning::Influence| {
                classes[i.bone as usize].is_none_or(|source| region.allows(source))
            };
            if row.iter().all(|i| i.weight == 0. || keep(i)) {
                continue;
            }
            let mut allowed: Vec<_> = row
                .iter()
                .filter(|i| i.weight > 0. && keep(i))
                .map(|i| (i.bone, i.weight))
                .collect();
            if allowed.is_empty() {
                allowed.push((fallback, 1.));
            }
            write_influences(row, allowed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skinning::Influence;

    #[test]
    fn rejects_stale_and_invalid_votes() {
        let mut d = Evidence {
            version: 1,
            vertex_signature: format!("{:016x}", 7),
            views: 12,
            votes: vec![[0; 24]],
        };
        assert!(d.validate(7, 1).is_ok());
        assert!(d.validate(8, 1).is_err());
        assert!(d.validate(7, 2).is_err());
        d.votes[0][6] = 7;
        d.votes[0][9] = 5;
        assert_eq!(channels(&d.votes[0])[2], 12.);
        d.votes[0][12] = 1;
        assert!(d.validate(7, 1).is_err());
    }

    #[test]
    fn removes_secondary_leaks_and_restores_empty_rows() {
        let map = BodyRegionMap {
            labels: vec![Pelvis, Forearm(true), Forearm(true)],
            fallback: vec![0, 1, 1],
            ..Default::default()
        };
        let i = |bone, weight| Influence { bone, weight };
        let z = i(0, 0.);
        let mut w = SkinWeights {
            solver: String::new(),
            palette: ["pelvis", "forearm_l", "upper_arm_l", "forearm_r"]
                .map(String::from)
                .to_vec(),
            jaw_region: None,
            per_vertex: vec![
                [i(0, 0.999), i(1, 0.001), z, z],
                [i(0, 1.), z, z, z],
                [i(1, 0.5), i(2, 0.3), i(3, 0.2), z],
            ],
        };
        map.constrain(&mut w);
        assert_eq!(w.per_vertex[0][0].weight, 1.);
        assert_eq!(w.per_vertex[1][0].bone, 1);
        assert_eq!(w.per_vertex[1][0].weight, 1.);
        assert_eq!(w.per_vertex[2][0].weight, 0.625);
        assert_eq!(w.per_vertex[2][1].bone, 2);
        assert_eq!(w.per_vertex[2][2].weight, 0.);
    }
}
