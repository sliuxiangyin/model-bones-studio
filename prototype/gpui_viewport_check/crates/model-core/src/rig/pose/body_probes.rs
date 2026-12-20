//! P1 body semantic pose probes.

use glam::Vec3;

use crate::config::BoneName;

// --- Semantic pose probes (P1-4) ----------------------------------------------

/// What a probe asserts about the mean displacement of its region.
pub enum Expectation {
    /// Mean delta along one SHA axis (0=x, 1=y, 2=z) must carry `sign` and
    /// exceed `min_magnitude` in source-scene units.
    DeltaAxis {
        axis: usize,
        sign: f32,
        min_magnitude: f32,
    },
    /// The region must measurably move (mean displacement threshold).
    Moved { min_mean_displacement: f32 },
}

#[derive(Clone, Copy)]
pub enum RegionKind {
    Arm { left: bool },
    Leg { left: bool },
    Neck,
    Head,
    Torso,
}

pub struct PoseProbe {
    pub name: &'static str,
    /// Short GUI button label.
    pub label: &'static str,
    pub bone: &'static str,
    /// Bind-local rotation axis: 0 = +X, 1 = +Y, 2 = +Z.
    pub axis: usize,
    pub degrees: f32,
    /// Region derived from the named bind bones and character bounds.
    pub region: RegionKind,
    pub expectation: Expectation,
}

pub fn probe_height(bind: &super::RigBind) -> f32 {
    let points =
        (0..bind.bone_count()).flat_map(|index| [bind.bone_head(index), bind.bone_tail(index)]);
    let (min_z, max_z) = points.fold(
        (f32::INFINITY, f32::NEG_INFINITY),
        |(min_z, max_z), point| (min_z.min(point.z), max_z.max(point.z)),
    );
    (max_z - min_z).max(1e-5)
}

/// Interior portions of bind segments, in SHA units. A slanted arm must not
/// pull the entire torso into its sample as a single axis-aligned box would.
pub(crate) struct ProbeRegion(Vec<(Vec3, Vec3, f32)>);
impl ProbeRegion {
    pub(crate) fn new(kind: RegionKind, bind: &super::RigBind) -> Self {
        let h = probe_height(bind);
        let mut segments = Vec::new();
        let mut add = |name: &str, start: f32, end: f32, r: f32| {
            if let Some(i) = bind.bone_index(name) {
                let (a, b) = (bind.bone_head(i), bind.bone_tail(i));
                segments.push((a.lerp(b, start), a.lerp(b, end), r * h));
            }
        };
        match kind {
            RegionKind::Arm { left } => {
                add(
                    if left { "upper_arm_l" } else { "upper_arm_r" },
                    0.4,
                    0.85,
                    0.04,
                );
                add(
                    if left { "forearm_l" } else { "forearm_r" },
                    0.15,
                    0.9,
                    0.035,
                );
                add(if left { "hand_l" } else { "hand_r" }, 0.2, 0.85, 0.028);
            }
            RegionKind::Leg { left } => {
                add(if left { "thigh_l" } else { "thigh_r" }, 0.5, 0.9, 0.048);
                add(if left { "shin_l" } else { "shin_r" }, 0.1, 0.9, 0.04);
            }
            RegionKind::Neck => add("neck", 0.1, 0.9, 0.05),
            RegionKind::Head => add("head", 0.3, 0.85, 0.065),
            RegionKind::Torso => {
                add("spine_02", 0.25, 0.9, 0.072);
                add("chest", 0., 0.42, 0.07);
            }
        }
        Self(segments)
    }
    pub(crate) fn contains(&self, p: Vec3) -> bool {
        self.0.iter().any(|&(a, b, r)| {
            let axis = b - a;
            let t = axis.dot(p - a) / axis.length_squared();
            (0.0..=1.0).contains(&t) && (p - a - axis * t).length_squared() <= r * r
        })
    }
}

/// The nine SHA V1 local-axis probes with direction expectations taken from
/// the Blender reference runs (`P1-主体骨架与蒙皮原型记录.md`).
pub fn probes() -> Vec<PoseProbe> {
    vec![
        PoseProbe {
            name: "left_arm_raise",
            label: "左抬臂 25°",
            bone: BoneName::UpperArmL.as_str(),
            axis: 2,
            degrees: 25.0,
            region: RegionKind::Arm { left: true },
            expectation: Expectation::DeltaAxis {
                axis: 2,
                sign: 1.0,
                min_magnitude: 0.2,
            },
        },
        PoseProbe {
            name: "right_arm_raise",
            label: "右抬臂 25°",
            bone: BoneName::UpperArmR.as_str(),
            axis: 2,
            degrees: -25.0,
            region: RegionKind::Arm { left: false },
            expectation: Expectation::DeltaAxis {
                axis: 2,
                sign: 1.0,
                min_magnitude: 0.2,
            },
        },
        PoseProbe {
            name: "left_elbow_flex",
            label: "左屈肘 35°",
            bone: BoneName::ForearmL.as_str(),
            axis: 0,
            degrees: 35.0,
            region: RegionKind::Arm { left: true },
            expectation: Expectation::DeltaAxis {
                axis: 1,
                sign: -1.0,
                min_magnitude: 0.15,
            },
        },
        PoseProbe {
            name: "right_elbow_flex",
            label: "右屈肘 35°",
            bone: BoneName::ForearmR.as_str(),
            axis: 0,
            degrees: 35.0,
            region: RegionKind::Arm { left: false },
            expectation: Expectation::DeltaAxis {
                axis: 1,
                sign: -1.0,
                min_magnitude: 0.15,
            },
        },
        PoseProbe {
            name: "left_knee_flex",
            label: "左屈膝 28°",
            bone: BoneName::ShinL.as_str(),
            axis: 0,
            degrees: 28.0,
            region: RegionKind::Leg { left: true },
            expectation: Expectation::DeltaAxis {
                axis: 1,
                sign: -1.0,
                min_magnitude: 0.05,
            },
        },
        PoseProbe {
            name: "right_knee_flex",
            label: "右屈膝 28°",
            bone: BoneName::ShinR.as_str(),
            axis: 0,
            degrees: 28.0,
            region: RegionKind::Leg { left: false },
            expectation: Expectation::DeltaAxis {
                axis: 1,
                sign: -1.0,
                min_magnitude: 0.05,
            },
        },
        PoseProbe {
            name: "neck_turn",
            label: "转颈 15°",
            bone: BoneName::Neck.as_str(),
            axis: 1,
            degrees: 15.0,
            region: RegionKind::Neck,
            expectation: Expectation::Moved {
                min_mean_displacement: 0.02,
            },
        },
        PoseProbe {
            name: "head_turn",
            label: "转头 15°",
            bone: BoneName::Head.as_str(),
            axis: 1,
            degrees: 15.0,
            region: RegionKind::Head,
            expectation: Expectation::Moved {
                min_mean_displacement: 0.03,
            },
        },
        PoseProbe {
            name: "torso_twist",
            label: "转躯干 15°",
            bone: BoneName::Chest.as_str(),
            axis: 1,
            degrees: 15.0,
            region: RegionKind::Torso,
            expectation: Expectation::Moved {
                min_mean_displacement: 0.04,
            },
        },
    ]
}

pub struct ProbeOutcome {
    pub name: String,
    pub bone: String,
    pub vertices: usize,
    pub mean_displacement: f32,
    pub max_displacement: f32,
    pub mean_delta: Vec3,
    pub passed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn region_moves_and_scales_with_the_rig() {
        use crate::skeleton::{DraftSkeleton, RigStatus, SkeletonBone};
        for scale in [0.25, 1., 4.] {
            let base = Vec3::new(1., 2., 3.);
            let rig = DraftSkeleton {
                status: RigStatus::Draft,
                character_height: scale,
                bones: vec![SkeletonBone {
                    name: "head".into(),
                    parent: None,
                    head: base,
                    tail: base + Vec3::Z * scale,
                    deform: true,
                    axes: glam::Mat3::IDENTITY,
                }],
            };
            let bind = crate::pose::RigBind::build(&rig);
            let region = ProbeRegion::new(RegionKind::Head, &bind);
            assert!(region.contains(base + Vec3::new(0.02, 0., 0.6) * scale));
            assert!(!region.contains(base + Vec3::new(0.2, 0., 0.6) * scale));
            assert!(!ProbeRegion::new(RegionKind::Arm { left: true }, &bind).contains(base));
        }
    }
}
