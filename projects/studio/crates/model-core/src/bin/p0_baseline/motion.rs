//! SHA bind-pose baseline. Regions use only bind geometry, never influences. Displacements
//! compare two CPU LBS outputs (posed vs neutral) to cancel inverse-bind roundoff.
//! Each body vertex has one vote; no clothing, morphs, IK or ground correction.

use anyhow::{Context, Result, ensure};
use model_core::{
    BoneName::*,
    loader::LoadedCharacter,
    pose::{self, FingerPoseKind, PoseState, RigBind},
};
use serde_json::{Value, json};

mod geometry;
use geometry::{Region, sample, surface};

pub(super) fn measure(model: &LoadedCharacter) -> Result<Value> {
    let bind = RigBind::build(&model.skeleton);
    let height = model.skeleton.character_height;
    ensure!(
        height.is_finite() && height > 0.,
        "invalid character height"
    );
    let mesh = &model.body_mesh;
    let palette = pose::palette_to_bone_indices(&bind, &model.weights);
    let skin = |state: &PoseState| {
        let joints = pose::compute_joint_matrices(&bind, state);
        pose::cpu_skin(mesh, &model.weights, &joints, &palette)
    };
    let rest = PoseState::rest(bind.bone_count());
    let neutral = skin(&rest);
    let mut rows = Vec::new();
    for (id, state, target, guard) in cases(&bind)? {
        let posed = skin(&state);
        let stats = sample(&mesh.positions, &neutral, &posed, height, target, guard)
            .with_context(|| format!("{id}: region sampling"))?;
        let (n, stretch, area, stretched, compressed) =
            surface(mesh, &posed).with_context(|| format!("{id}: surface"))?;
        let angles: serde_json::Map<_, _> = bind
            .names
            .iter()
            .zip(&state.angles)
            .filter(|(_, xyz)| **xyz != [0.; 3])
            .map(|(name, xyz)| (name.clone(), json!(xyz)))
            .collect();
        rows.push(json!({
            "id": id, "local_xyz_deg": angles,
            "target_n": stats.target_n, "guard_n": stats.guard_n,
            "target_mean_pct": stats.mean, "guard_p95_pct": stats.p95,
            "guard_max_pct": stats.max, "triangle_n": n,
            "stretch_p99": stretch, "area_min_ratio": area,
            "stretch_gt_1_5": stretched, "area_lt_half": compressed,
        }));
    }
    Ok(Value::Array(rows))
}

type Case = (&'static str, PoseState, Region, Region);

fn cases(bind: &RigBind) -> Result<Vec<Case>> {
    let mut cases = Vec::new();
    let index = |bone: model_core::BoneName| {
        bind.bone_index(bone.as_str())
            .with_context(|| format!("missing {}", bone.as_str()))
    };
    let region = |bone, start, end, radius| -> Result<Region> {
        let i = index(bone)?;
        Region::new(bind.bone_head(i), bind.bone_tail(i), start, end, radius)
    };
    // Capsule endpoints and radius are fractions of each bind bone's length.
    let fore_l = region(ForearmL, 0.45, 0.8, 0.26)?;
    let fore_r = region(ForearmR, 0.45, 0.8, 0.26)?;
    let chest = region(Chest, 0., 0.4, 0.85)?.without_caps();
    let shin_l = region(ShinL, 0.35, 0.8, 0.23)?;
    let shin_r = region(ShinR, 0.35, 0.8, 0.23)?;
    let mut add =
        |id, rotations: &[(model_core::BoneName, usize, f32)], target, guard| -> Result<()> {
            let mut state = PoseState::rest(bind.bone_count());
            for &(bone, axis, degrees) in rotations {
                state.set_axis_rotation(index(bone)?, axis, degrees);
            }
            cases.push((id, state, target, guard));
            Ok(())
        };
    add("left_arm_raise", &[(UpperArmL, 2, 45.)], fore_l, fore_r)?;
    add("right_arm_raise", &[(UpperArmR, 2, -45.)], fore_r, fore_l)?;
    add(
        "arms_overhead",
        &[(UpperArmL, 2, 85.), (UpperArmR, 2, -85.)],
        fore_l.union(fore_r),
        chest,
    )?;
    add("left_arm_90", &[(UpperArmL, 2, 90.)], fore_l, chest)?;
    add("right_arm_90", &[(UpperArmR, 2, -90.)], fore_r, chest)?;
    let upper = region(UpperArmL, 0.2, 0.45, 0.29)?;
    add("left_elbow_90", &[(ForearmL, 0, 90.)], fore_l, upper)?;
    add("left_elbow_130", &[(ForearmL, 0, 130.)], fore_l, upper)?;
    add(
        "left_wrist",
        &[(HandL, 0, -45.)],
        region(HandL, 0.65, 1., 0.45)?,
        region(ForearmL, 0.2, 0.5, 0.25)?,
    )?;
    // HingeFront: local +Z points forward (-SHA Y); positive X lifts a thigh
    // forward, negative X folds a shin back. Squat is a fixed-pelvis FK test.
    add("left_leg_raise", &[(ThighL, 0, 90.)], shin_l, shin_r)?;
    add(
        "left_knee",
        &[(ShinL, 0, -90.)],
        shin_l,
        region(ThighL, 0.15, 0.4, 0.28)?,
    )?;
    add(
        "squat",
        &[
            (ThighL, 0, 100.),
            (ThighR, 0, 100.),
            (ShinL, 0, -130.),
            (ShinR, 0, -130.),
        ],
        shin_l.union(shin_r),
        chest,
    )?;
    let head = region(Head, 0.45, 0.8, 0.8)?;
    add("head_turn", &[(Head, 1, 45.)], head, chest)?;
    // UpProjection: local -Z points down. Pure hinge, no condylar slide.
    add(
        "jaw_open",
        &[(Jaw, 0, -20.)],
        region(Jaw, 0.92, 1., 0.28)?,
        region(Head, 0.8, 1., 0.55)?,
    )?;
    fingers(bind, &mut cases)?;
    Ok(cases)
}

fn fingers(bind: &RigBind, cases: &mut Vec<Case>) -> Result<()> {
    let fist = pose::finger_pose(bind, FingerPoseKind::Fist, true);
    let mut index = PoseState::rest(bind.bone_count());
    let mut tips = Vec::new();
    for finger in ["index", "middle", "ring", "pinky"] {
        for segment in 1..=3 {
            let name = format!("{finger}_{segment:02}_l");
            let i = bind
                .bone_index(&name)
                .with_context(|| format!("missing {name}"))?;
            if finger == "index" {
                index.angles[i] = fist.angles[i];
            }
            if segment == 3 {
                tips.push(Region::new(
                    bind.bone_head(i),
                    bind.bone_tail(i),
                    0.35,
                    0.85,
                    0.48,
                )?);
            }
        }
    }
    let palm = bind.bone_index(HandL.as_str()).context("missing hand_l")?;
    let base = Region::new(bind.bone_head(palm), bind.bone_tail(palm), 0.2, 0.4, 0.32)?;
    let others = tips[1].union(tips[2]).union(tips[3]);
    cases.push(("left_fist", fist, tips[0].union(others), base));
    cases.push(("left_index", index, tips[0], others));
    Ok(())
}
