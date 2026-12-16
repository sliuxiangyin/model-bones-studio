//! P1 body semantic pose probes.

use glam::Vec3;

use crate::config::BoneName;

// --- Semantic pose probes (P1-4) ----------------------------------------------

/// What a probe asserts about the mean displacement of its region.
pub enum Expectation {
    /// Mean delta along one SHA axis (0=x, 1=y, 2=z) must carry `sign` and
    /// exceed `min_magnitude` in source-scene units.
    DeltaAxis { axis: usize, sign: f32, min_magnitude: f32 },
    /// The region must measurably move (mean displacement threshold).
    Moved { min_mean_displacement: f32 },
}

pub struct PoseProbe {
    pub name: &'static str,
    /// Short GUI button label.
    pub label: &'static str,
    pub bone: &'static str,
    /// Bind-local rotation axis: 0 = +X, 1 = +Y, 2 = +Z.
    pub axis: usize,
    pub degrees: f32,
    /// Region selector over bind positions (SHA space), mirroring the
    /// Blender probe regions.
    pub region: fn(Vec3) -> bool,
    pub expectation: Expectation,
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
            region: |p| p.x > 1.25 && 4.85 < p.z && p.z < 5.35,
            expectation: Expectation::DeltaAxis { axis: 2, sign: 1.0, min_magnitude: 0.2 },
        },
        PoseProbe {
            name: "right_arm_raise",
            label: "右抬臂 25°",
            bone: BoneName::UpperArmR.as_str(),
            axis: 2,
            degrees: -25.0,
            region: |p| p.x < -1.25 && 4.85 < p.z && p.z < 5.35,
            expectation: Expectation::DeltaAxis { axis: 2, sign: 1.0, min_magnitude: 0.2 },
        },
        PoseProbe {
            name: "left_elbow_flex",
            label: "左屈肘 35°",
            bone: BoneName::ForearmL.as_str(),
            axis: 0,
            degrees: 35.0,
            region: |p| p.x > 1.25 && 4.85 < p.z && p.z < 5.35,
            expectation: Expectation::DeltaAxis { axis: 1, sign: -1.0, min_magnitude: 0.15 },
        },
        PoseProbe {
            name: "right_elbow_flex",
            label: "右屈肘 35°",
            bone: BoneName::ForearmR.as_str(),
            axis: 0,
            degrees: 35.0,
            region: |p| p.x < -1.25 && 4.85 < p.z && p.z < 5.35,
            expectation: Expectation::DeltaAxis { axis: 1, sign: -1.0, min_magnitude: 0.15 },
        },
        PoseProbe {
            name: "left_knee_flex",
            label: "左屈膝 28°",
            bone: BoneName::ShinL.as_str(),
            axis: 0,
            degrees: 28.0,
            region: |p| 0.1 < p.x && p.x < 0.7 && 0.4 < p.z && p.z < 2.3,
            expectation: Expectation::DeltaAxis { axis: 1, sign: -1.0, min_magnitude: 0.05 },
        },
        PoseProbe {
            name: "right_knee_flex",
            label: "右屈膝 28°",
            bone: BoneName::ShinR.as_str(),
            axis: 0,
            degrees: 28.0,
            region: |p| -0.7 < p.x && p.x < -0.1 && 0.4 < p.z && p.z < 2.3,
            expectation: Expectation::DeltaAxis { axis: 1, sign: -1.0, min_magnitude: 0.05 },
        },
        PoseProbe {
            name: "neck_turn",
            label: "转颈 15°",
            bone: BoneName::Neck.as_str(),
            axis: 1,
            degrees: 15.0,
            region: |p| 4.9 < p.z && p.z < 6.2,
            expectation: Expectation::Moved { min_mean_displacement: 0.02 },
        },
        PoseProbe {
            name: "head_turn",
            label: "转头 15°",
            bone: BoneName::Head.as_str(),
            axis: 1,
            degrees: 15.0,
            region: |p| p.z > 5.75,
            expectation: Expectation::Moved { min_mean_displacement: 0.03 },
        },
        PoseProbe {
            name: "torso_twist",
            label: "转躯干 15°",
            bone: BoneName::Chest.as_str(),
            axis: 1,
            degrees: 15.0,
            region: |p| -0.5 < p.z && p.z < 5.2,
            expectation: Expectation::Moved { min_mean_displacement: 0.04 },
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

