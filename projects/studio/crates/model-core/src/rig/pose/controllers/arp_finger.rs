use super::{FINGER_BONES, PoseState, RigBind, Vec3};

/// Studio FK angles in degrees, proximal to distal. ARP driver inputs in radians.
/// The first control's scale drives bend_all, not deform bone scale.
fn flexion(fk: Vec3, bend: f32, grasp: f32, scale_x: f32) -> Option<Vec3> {
    let driven = -bend - grasp - (1.0 - scale_x) * 2.5;
    // COPY_ROTATION has influence 0 on the first phalanx and 1 on both
    // downstream _rot parents. Blender decomposes the driver as local Euler X.
    let x = driven.sin().atan2(driven.cos()).to_degrees();
    let angles = fk + Vec3::new(0.0, x, x);
    angles.is_finite().then_some(angles)
}

impl PoseState {
    /// Absolute X-only FK for one default ARP finger. Slot matches finger_slot.
    /// `fk` uses Studio degrees. `bend_all` and `fingers_grasp` use ARP radians.
    /// Missing chains and invalid inputs leave the previous pose intact.
    pub fn solve_arp_finger_fk(
        &mut self,
        bind: &RigBind,
        (side, finger): (usize, usize),
        fk: Vec3,
        bend_all: f32,
        fingers_grasp: f32,
        scale_x: f32,
    ) -> bool {
        self.solve_arp_finger_xyz(
            bind,
            (side, finger),
            fk.to_array().map(|x| [x, 0.0, 0.0]),
            bend_all,
            fingers_grasp,
            scale_x,
        )
    }

    /// Local XYZ degrees per phalanx. ARP's _rot parents prepend X rotation
    /// to each control, so Rx(driver) * Rx(x) * Ry(y) * Rz(z) preserves Y/Z.
    pub fn solve_arp_finger_xyz(
        &mut self,
        bind: &RigBind,
        (side, finger): (usize, usize),
        fk_xyz: [[f32; 3]; 3],
        bend_all: f32,
        fingers_grasp: f32,
        scale_x: f32,
    ) -> bool {
        if !fk_xyz.iter().flatten().all(|a| a.is_finite()) {
            return false;
        }
        let fk = Vec3::from_array(fk_xyz.map(|angles| angles[0]));
        let Some(chain) = FINGER_BONES.get(side).and_then(|hand| hand.get(finger)) else {
            return false;
        };
        let [Some(a), Some(b), Some(c)] = chain.map(|name| bind.bone_index(name)) else {
            return false;
        };
        if self.angles.len() != bind.bone_count()
            || bind.parent_index[b] != Some(a)
            || bind.parent_index[c] != Some(b)
        {
            return false;
        }
        let Some(angles) = flexion(fk, bend_all, fingers_grasp, scale_x) else {
            return false;
        };
        for (slot, index) in [a, b, c].into_iter().enumerate() {
            let [_, y, z] = fk_xyz[slot];
            self.angles[index] = [angles[slot], y, z];
        }
        true
    }
}

#[cfg(test)]
pub(super) fn replay(
    bind: &RigBind,
    bones: &[(usize, &String, glam::Mat4)],
    samples: &[(Vec3, Vec<(usize, f32)>)],
    capture: &serde_json::Value,
    group: &str,
    scale: f32,
    matrix: impl Fn(&serde_json::Value) -> glam::Mat4,
    check: &mut impl FnMut(&str, &[glam::Mat4], &[glam::Mat4]),
) -> anyhow::Result<()> {
    use glam::{Mat3, Mat4};
    let mut pose = PoseState::rest(bind.bone_count());
    let mut worst = [0.0_f32; 3];
    let frames = capture[group].as_array().unwrap();
    let expected = match group {
        "sequence_cases" => 17,
        "thumb_cases" => 10,
        "finger_cases" => 22,
        "switch_cases" | "twist_cases" => 24,
        _ => anyhow::bail!("unknown group {group}"),
    };
    assert_eq!(frames.len(), expected);
    // Optional bridge to the Blender Armature modifier and viewport-render test.
    let mut volume = None;
    if group == "sequence_cases"
        && let Some(dir) = std::env::var_os("ARP_VOLUME_DIR")
    {
        let dir = std::path::PathBuf::from(dir).canonicalize()?;
        anyhow::ensure!(dir.iter().any(|part| part == "tests"));
        let names: Vec<_> = bones.iter().map(|&(i, name, _)| (i, name)).collect();
        let mut axes = std::fs::File::create_new(dir.join("axes.bin"))?;
        for &(i, _) in &names {
            for x in bind.bone_axes(i).to_cols_array() {
                std::io::Write::write_all(&mut axes, &x.to_le_bytes())?;
            }
        }
        let points: Vec<_> = samples
            .iter()
            .map(|(p, row)| ((*p / scale).to_array(), row))
            .collect();
        serde_json::to_writer(
            std::fs::File::create_new(dir.join("weights.json"))?,
            &(names, points),
        )?;
        volume = Some(std::io::BufWriter::new(std::fs::File::create_new(
            dir.join("studio.bin"),
        )?));
    }
    let mut outbound = Vec::new();
    let mut drift = [0.0_f32; 2];
    for (step, case) in frames.iter().enumerate() {
        let label = case["label"].as_str().unwrap();
        if group == "sequence_cases" {
            assert_eq!(label, format!("sequence/{step}"));
            // Blender stores absolute master channels. Studio applies world deltas.
            let delta = |key: &str| {
                let prev = if step == 0 {
                    0.0
                } else {
                    frames[step - 1][key].as_f64().unwrap()
                };
                (case[key].as_f64().unwrap() - prev) as f32
            };
            pose.apply_arp_cog(
                bind,
                Vec3::Z * delta("shift") * scale,
                Mat3::from_rotation_z(delta("turn")),
            );
            let curl = (case["curl"].as_f64().unwrap() as f32).to_degrees();
            let grasp = case["grasp"].as_f64().unwrap() as f32;
            for side in 0..2 {
                for limb in ["arm", "leg"] {
                    super::arp_ik::drive_twist(
                        &mut pose,
                        bind,
                        &case["limbs"][side][limb],
                        side,
                        scale,
                    )?;
                }
                for digit in 0..5 {
                    assert!(pose.solve_arp_finger_fk(
                        bind,
                        (side, digit),
                        Vec3::X * curl,
                        0.0,
                        grasp,
                        1.0
                    ));
                }
            }
        } else {
            let side = match case["side"].as_str() {
                Some("l") => 0,
                Some("r") => 1,
                _ => anyhow::bail!("invalid side in {label}"),
            };
            if group == "thumb_cases" {
                let xyz: [[f32; 3]; 3] = serde_json::from_value(case["angles"].clone())?;
                let bend = case["bend"].as_f64().unwrap() as f32;
                assert!(pose.solve_arp_finger_xyz(
                    bind,
                    (side, 0),
                    xyz.map(|a| a.map(f32::to_degrees)),
                    bend,
                    0.0,
                    1.0
                ));
            } else if group == "switch_cases" {
                super::arp_ik::drive_switch(&mut pose, bind, case, step, scale)?;
            } else if group == "twist_cases" {
                super::arp_ik::drive_twist(&mut pose, bind, case, side, scale)?;
            } else {
                let grasp = case["grasp"].as_f64().unwrap() as f32;
                for (i, digit) in ["thumb", "index", "middle", "ring", "pinky"]
                    .into_iter()
                    .enumerate()
                {
                    let [a, b, c, bend, sx]: [f32; 5] =
                        serde_json::from_value(case["inputs"][digit].clone())?;
                    assert!(pose.solve_arp_finger_fk(
                        bind,
                        (side, i),
                        Vec3::from_array([a, b, c].map(f32::to_degrees)),
                        bend,
                        grasp,
                        sx
                    ));
                }
            }
        }
        let actual = crate::rig::pose::compute_joint_matrices(bind, &pose);
        if let Some(writer) = &mut volume {
            use std::io::Write;
            for &(i, _, _) in bones {
                let mut m = actual[i];
                m.w_axis = (m.w_axis.truncate() / scale).extend(1.0);
                for v in m.to_cols_array() {
                    writer.write_all(&v.to_le_bytes())?;
                }
            }
            writer.flush()?;
        }
        if group == "sequence_cases" {
            let mid = frames.len() / 2;
            if step < mid {
                outbound.push(actual.clone());
            } else if step > mid {
                let mirror = &frames[frames.len() - 1 - step];
                assert_eq!(
                    capture["frames"][label],
                    capture["frames"][mirror["label"].as_str().unwrap()]
                );
                let earlier = outbound.pop().unwrap();
                for &(i, name, inverse) in bones {
                    let diff = (actual[i] - earlier[i]) * inverse.inverse();
                    let pos = diff.w_axis.length() / scale;
                    let rot = Mat3::from_mat4(diff)
                        .to_cols_array()
                        .into_iter()
                        .map(f32::abs)
                        .fold(0.0_f32, f32::max);
                    assert!(
                        diff.is_finite() && pos < 0.0001 && rot < 0.001,
                        "round trip {label} {name}: {pos} {rot}"
                    );
                    drift[0] = drift[0].max(pos);
                    drift[1] = drift[1].max(rot);
                }
            }
        }
        let mut reference = vec![Mat4::IDENTITY; bind.bone_count()];
        for &(i, name, inverse) in bones {
            let expected = matrix(&capture["frames"][label][name]);
            reference[i] = expected * inverse;
            let got = actual[i] * inverse.inverse();
            assert!(got.is_finite() && expected.is_finite());
            let pos = got.w_axis.distance(expected.w_axis) / scale;
            let rot = Mat3::from_mat4(got - expected)
                .to_cols_array()
                .into_iter()
                .map(f32::abs)
                .fold(0.0_f32, f32::max);
            if std::env::var("ARP_TRACE_FRAME").as_deref() == Ok(label) && name.ends_with(".l") {
                let rest = inverse.inverse();
                let basis = bind.world_rotation(i, &PoseState::rest(bind.bone_count()));
                let rest_err = (basis - Mat3::from_mat4(rest))
                    .to_cols_array()
                    .into_iter()
                    .map(f32::abs)
                    .fold(0.0, f32::max);
                eprintln!(
                    "{name} head_mm={} rot={rot} rest_rot={rest_err} rest_mm={}",
                    pos * 1000.,
                    bind.bone_head(i).distance(rest.w_axis.truncate()) * 1000. / scale
                );
            }
            assert!(pos < 0.0001 && rot < 0.001, "{label} {name}: {pos} {rot}");
            worst[0] = worst[0].max(pos);
            worst[1] = worst[1].max(rot);
        }
        check(label, &actual, &reference);
        let mut peak = (0.0_f32, 0);
        for (vertex, (p, row)) in samples.iter().enumerate() {
            let mut delta = Vec3::ZERO;
            for &(j, w) in row {
                delta += (actual[j].transform_point3(*p) - reference[j].transform_point3(*p)) * w;
            }
            let err = delta.length() / scale;
            assert!(err.is_finite(), "{label} vertex {vertex}");
            if err > peak.0 {
                peak = (err, vertex);
            }
        }
        if peak.0 > worst[2] {
            worst[2] = peak.0;
            eprintln!("{group} {label} peak vertex {} error {} m", peak.1, peak.0);
        }
        if peak.0 >= 0.0001 {
            let (p, row) = &samples[peak.1];
            for &(j, w) in row {
                let diff =
                    (actual[j].transform_point3(*p) - reference[j].transform_point3(*p)) / scale;
                eprintln!("{} weight {w} displacement {diff:?}", bind.names[j]);
            }
            anyhow::bail!("{label} vertex {} maximum {} m", peak.1, peak.0);
        }
    }
    if group == "sequence_cases" {
        assert!(outbound.is_empty());
        eprintln!("ARP round trip position/axis {drift:?}");
    }
    eprintln!("ARP {group} {} frames max {worst:?}", frames.len());
    Ok(())
}

#[test]
fn default_finger_driver_channels() {
    let fk = Vec3::from_array([-0.42, -0.83, -0.57].map(f32::to_degrees));
    let mixed = flexion(fk, 0.1, 0.35, 0.91).unwrap() * (std::f32::consts::PI / 180.0);
    assert!(mixed.abs_diff_eq(Vec3::new(-0.42, -1.505, -1.245), 1e-6));
    assert_eq!(flexion(Vec3::ZERO, 0.0, 0.0, 1.0), Some(Vec3::ZERO));
    assert!(flexion(fk, f32::NAN, 0.0, 1.0).is_none());
}
