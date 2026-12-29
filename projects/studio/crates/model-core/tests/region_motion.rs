//! Independent bind-space hip samples. Do not select using predicted regions or weights.
use anyhow::{Result, ensure};
use model_core::{
    loader::{BindingMode, load_glb_with_binding},
    pose::{PoseState, RigBind, compute_joint_matrices, cpu_skin, palette_to_bone_indices},
};
use std::path::Path;

#[test]
#[ignore = "local character assets and converted template"]
fn forearm_rotation_leaves_hips_stationary() -> Result<()> {
    let root = Path::new("../../../..");

    for name in ["role-1_export", "role-1", "nren-12_preview"] {
        // Reuse only the static geometry and annotations, excluding AI votes.
        let source = root.join("workspace/characters");
        let copy =
            std::env::current_dir()?.join(format!("region-check-{}-{name}", std::process::id()));
        std::fs::create_dir(&copy)?;
        let scratch = Scratch(copy);
        for suffix in [
            ".glb",
            ".body-landmarks.json",
            ".part-classification.json",
            "_hand_joints.json",
        ] {
            let file = format!("{name}{suffix}");
            if source.join(&file).try_exists()? {
                std::fs::copy(source.join(&file), scratch.0.join(&file))?;
            }
        }
        let geometry = load_glb_with_binding(
            &scratch.0.join(format!("{name}.glb")),
            &BindingMode::Adaptive,
        )?;
        ensure!(!geometry.regions.as_ref().unwrap().bodypix);
        check_motion(&format!("{name} geometry"), &geometry)?;
        for mode in [
            BindingMode::Adaptive,
            BindingMode::Smplx(root.join("assets/smplx/neutral.smplx.json")),
        ] {
            let m = load_glb_with_binding(&root.join(format!("workspace/characters/{name}.glb")), &mode)?;
            let regions = m.regions.as_ref().unwrap();
            ensure!(
                regions.bodypix && regions.supported > 0,
                "missing votes for {name}"
            );
            check_motion(name, &m)?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires local character assets and calibrated body landmarks in the test workdir"]
fn wrist_labels_track_the_joint_on_both_models() -> Result<()> {
    use model_core::{
        BoneName,
        loader::BodyRegion::{Forearm, Hand},
    };
    for name in ["nren-12_preview", "role-1_export"] {
        let path = Path::new("../../../../workspace/characters").join(format!("{name}.glb"));
        let model = load_glb_with_binding(&path, &BindingMode::Adaptive)?;
        for (left, arm, palm) in [
            (true, BoneName::ForearmL, BoneName::HandL),
            (false, BoneName::ForearmR, BoneName::HandR),
        ] {
            let wrist = model.skeleton.bone(palm.as_str()).unwrap().head;
            let axis = wrist - model.skeleton.bone(arm.as_str()).unwrap().head;
            ensure!(
                axis.length() > 0.
                    && model
                        .body_mesh
                        .positions
                        .iter()
                        .any(|p| { p.distance(wrist) <= 0.35 * axis.length() }),
                "{name} {palm:?}: wrist outside mesh support, verify body landmarks first"
            );
            let mut first = f32::INFINITY;
            let mut last = f32::NEG_INFINITY;
            for (&p, &label) in model
                .body_mesh
                .positions
                .iter()
                .zip(&model.display_regions.labels)
            {
                let local = (p - wrist) / axis.length();
                let t = local.dot(axis.normalize());
                if label == Hand(left) {
                    first = first.min(t);
                }
                if label == Forearm(left) && local.length() <= 0.35 {
                    last = last.max(t);
                }
            }
            eprintln!("{name} {palm:?} first hand={first:.4}, last forearm={last:.4}");
            ensure!(
                first.is_finite()
                    && last.is_finite()
                    && first >= -0.041
                    && last <= 0.041
                    && first >= last
            );
        }
    }
    Ok(())
}

struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn check_motion(name: &str, m: &model_core::loader::LoadedCharacter) -> Result<()> {
    let rig = RigBind::build(&m.skeleton);
    let h = m.skeleton.character_height;
    let center = rig.bone_head(rig.bone_index("pelvis").unwrap());
    let mesh = &m.body_mesh;
    let hips: Vec<_> = mesh
        .positions
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let d = (*p - center) / h;
            (d.x.abs() < 0.135 && d.y.abs() < 0.145 && (-0.047..=0.068).contains(&d.z)).then_some(i)
        })
        .collect();
    ensure!(hips.len() > 100);
    let map = palette_to_bone_indices(&rig, &m.weights);
    let neutral = PoseState::rest(rig.bone_count());
    let skin =
        |pose: &PoseState| cpu_skin(mesh, &m.weights, &compute_joint_matrices(&rig, pose), &map);
    let rest = skin(&neutral);
    for side in ["l", "r"] {
        let bone = rig.bone_index(&format!("forearm_{side}")).unwrap();
        let mut pose = neutral.clone();
        pose.set_axis_rotation(bone, 0, 90.);
        let posed = skin(&pose);
        let mut count = 0;
        let mut max = 0_f32;
        let mut drift = 0_f32;
        for &i in &hips {
            for w in m.weights.per_vertex[i] {
                if map[w.bone as usize] == bone && w.weight > 0. {
                    count += 1;
                    max = max.max(w.weight)
                }
            }
            drift = drift.max(rest[i].distance(posed[i]) / h);
        }
        let elbow = rig.bone_head(bone);
        let axis = rig.bone_tail(bone) - elbow;
        let moving = mesh
            .positions
            .iter()
            .enumerate()
            .filter(|(_, p)| p.distance(elbow + 0.65 * axis) < h * 0.044)
            .filter(|(i, _)| rest[*i].distance(posed[*i]) > 0.02 * h)
            .count();
        eprintln!(
            "{name} {} {side}: hip={}/{} max={max:.6} drift/H={drift:.8} moving={moving}",
            m.weights.solver,
            count,
            hips.len()
        );
        if count != 0 || drift > 1e-6 || moving == 0 {
            anyhow::bail!("{name} {side} isolation failure");
        }
    }

    Ok(())
}
