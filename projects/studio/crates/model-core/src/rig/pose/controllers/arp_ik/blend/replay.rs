use super::*;
use serde_json::Value;
use std::path::Path;

fn matrix(v: &Value) -> Result<Mat4> {
    let rows: [[f32; 4]; 4] = serde_json::from_value(v.clone())?;
    Ok(Mat4::from_cols_array_2d(&rows).transpose())
}

fn points(path: &Path, count: usize) -> Result<Vec<Vec3>> {
    let bytes = std::fs::read(path)?;
    ensure!(bytes.len() == count * 12);
    Ok(bytes
        .chunks_exact(12)
        .map(|p| {
            Vec3::from_array(std::array::from_fn(|axis| {
                f32::from_le_bytes(p[axis * 4..axis * 4 + 4].try_into().unwrap())
            }))
        })
        .collect())
}

#[test]
#[ignore = "requires ARP_LIMB_BLEND_CAPTURE and matching isolated model"]
fn arp_limb_blend_replay() -> Result<()> {
    let path = crate::runtime::test_model_path()?;
    let mut loaded = crate::loader::load_glb(&path)?;
    let r = crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?;
    let mut bind = RigBind::build(&loaded.skeleton);
    bind.foot_rolls = r.foot_rolls;
    let bind = &bind;
    let capture_path =
        std::path::PathBuf::from(std::env::var_os("ARP_LIMB_BLEND_CAPTURE").context("capture")?);
    let capture: Value = serde_json::from_slice(&std::fs::read(&capture_path)?)?;
    let native = capture_path.with_file_name("native");
    let mut palettes = std::collections::BTreeMap::new();
    let body: Vec<_> = loaded
        .parts
        .iter()
        .filter(|p| p.is_body)
        .flat_map(|p| &loaded.vertices[p.vertex_start..p.vertex_start + p.vertex_count])
        .collect();
    ensure!(
        body.len()
            == capture["native"]["count"]
                .as_u64()
                .context("native samples")? as usize
    );
    let rest = points(&native.join("rest.bin"), body.len())?;
    let rows = body
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let p = crate::face_bones::glb_point_to_sha(Vec3::from_array(v.position));
            ensure!(p.distance(rest[i]) < 1e-6);
            let row = loaded.full_skin.get(&i).cloned().unwrap_or_else(|| {
                v.joints
                    .iter()
                    .zip(&v.weights)
                    .filter_map(|(&j, &w)| (w > 0.0).then_some((j as usize, w)))
                    .collect()
            });
            ensure!((row.iter().map(|(_, w)| w).sum::<f32>() - 1.0).abs() < 1e-5);
            Ok(row)
        })
        .collect::<Result<Vec<_>>>()?;
    let world = matrix(&capture["world"])?;
    let reference_rest: Option<Value> = std::env::var_os("ARP_BLEND_REST_DIAGNOSTIC")
        .map(std::fs::read)
        .transpose()?
        .map(|bytes| serde_json::from_slice(&bytes))
        .transpose()?;
    if let Some(rest) = &reference_rest {
        ensure!(
            rest["source_sha256"] == capture["source"],
            "reference input mismatch"
        );
    }
    let mut failures = 0;
    for (id, case) in capture["limbs"].as_object().context("limbs")? {
        let (limb, side) = id.split_once('_').context("limb id")?;
        let ctrl = format!("c_{limb}_ik.{side}");
        let end = bind.bone_index(&format!("{limb}.{side}")).context("end")?;
        let target = world.transform_point3(
            matrix(&case["frames"]["0.0"][&ctrl]["matrix"])?
                .w_axis
                .truncate(),
        );
        let ik_delta = Mat3::from_mat4(matrix(&case["inputs"][&ctrl])?);
        let names = if limb == "hand" {
            ["arm", "forearm", "hand"]
        } else {
            ["thigh", "leg", "foot"]
        };
        let fk_delta =
            names.map(|n| matrix(&case["inputs"][format!("c_{n}_fk.{side}")]).map(Mat3::from_mat4));
        let [a, b, c] = fk_delta;
        let length = |k: &str| case["stretch"][k].as_f64().unwrap() as f32;
        let mut base = PoseState::rest(bind.bone_count());
        if std::env::var_os("ARP_BLEND_EVALUATE_NEUTRAL").is_some() {
            base.reset_arp_controls(bind);
        }
        ensure!(base.set_arp_stretch_influence(end, length("ik"), length("auto")));
        let fk_toe_rotation = if limb == "foot" {
            Mat3::from_mat4(matrix(&case["inputs"][format!("c_toes_fk.{side}")])?)
        } else {
            Mat3::IDENTITY
        };
        let mut input = ArpLimbBlend {
            target,
            ik_rotation: ik_delta,
            fk_rotations: [a?, b?, c?],
            fk_toe_rotation,
            fk_length: length("fk"),
            influence: 0.0,
        };
        let mut result = base;
        let use_panel_state = std::env::var_os("ARP_LIMB_BLEND_PANEL").is_some();
        let scale = case["root_scale"].as_f64().unwrap_or(1.0) as f32;
        let cursor: [f32; 3] = case
            .get("cursor")
            .map_or(Ok([0.0; 3]), |v| serde_json::from_value(v.clone()))?;
        let toe: [f32; 3] = case
            .get("ik_toe")
            .map_or(Ok([0.0; 3]), |v| serde_json::from_value(v.clone()))?;
        let combined = scale != 1.0 || cursor != [0.0; 3] || toe != [0.0; 3];
        ensure!(
            !combined || use_panel_state,
            "roll and scale use the panel state path"
        );
        let mut yaw = 0.0_f32;
        let mut cog = [0.0_f32; 2];
        for (label, amount) in [
            ("0.0", 0.0),
            ("1.0", 1.0),
            ("0.25", 0.25),
            ("0.5", 0.5),
            ("0.75", 0.75),
            ("return", 0.0),
        ] {
            input.influence = amount;
            if combined && label == "0.0" {
                input.target = target / scale;
                ensure!(result.solve_arp_limb_blend(bind, id, input));
                if limb == "foot" {
                    ensure!(result.change_arp_foot_cursor(bind, id, Vec3::from_array(cursor)));
                    ensure!(result.change_arp_toe_rotation(bind, id, Vec3::from_array(toe)));
                }
                result.set_arp_root_scale(bind, scale);
                input.target = target;
            } else if !use_panel_state || label == "0.0" {
                ensure!(result.solve_arp_limb_blend(bind, id, input));
            } else {
                ensure!(result.set_arp_fk_influence(bind, id, amount));
                ensure!(result.arp_fk_influence(id) == Some(amount));
                if label == "1.0" {
                    let euler = |rotation: Mat3| {
                        let (z, y, x) = rotation.to_euler(glam::EulerRot::ZYX);
                        Vec3::new(x, y, z)
                    };
                    ensure!(result.change_arp_fk_angles(bind, id, input.fk_rotations.map(euler)));
                    ensure!(result.change_arp_fk_length(bind, id, input.fk_length));
                    if limb == "foot" {
                        ensure!(result.change_arp_fk_toes(bind, id, euler(input.fk_toe_rotation)));
                    }
                }
            }
            let next_yaw = case["yaws"][label].as_f64().unwrap_or(0.0) as f32;
            if next_yaw != yaw {
                ensure!(use_panel_state, "global turn uses the panel state path");
                let root = bind.bone_index("root.x").context("root")?;
                let before = result.clone();
                result.rotate_arp_root_local(bind, Mat3::from_rotation_z(next_yaw - yaw));
                result.update_arp_rotation(bind, &before, root);
                yaw = next_yaw;
            }
            if let Some(cogs) = case.get("cogs") {
                let next: [f32; 2] = serde_json::from_value(cogs[label].clone())?;
                if next != cog {
                    ensure!(use_panel_state, "COG uses the panel state path");
                    result.apply_arp_cog(
                        bind,
                        Vec3::Z * (next[0] - cog[0]) * scale * world.x_axis.x,
                        Mat3::from_rotation_z(next[1] - cog[1]),
                    );
                    cog = next;
                }
            }
            if let Some(edit) = case["fk_edits"].get(label) {
                ensure!(use_panel_state && (0.0..1.0).contains(&amount) && amount != 0.0);
                if let Some(length) = edit.get("length") {
                    let length = serde_json::from_value(length.clone())?;
                    ensure!(result.change_arp_fk_length(bind, id, length));
                    ensure!(result.arp_fk_length(id) == Some(length));
                }
                if let Some(toe) = edit.get("toe") {
                    let toe = Vec3::from_array(serde_json::from_value(toe.clone())?);
                    ensure!(result.change_arp_fk_toes(bind, id, toe));
                    ensure!(result.arp_fk_toes(id) == Some(toe));
                }
                ensure!(result.arp_fk_influence(id) == Some(amount));
                eprintln!("{id} {label}: applied FK edits {edit}");
            }
            let mut peak = (0.0, "");
            let mut axes_peak = (0.0, "");
            let joints = compute_joint_matrices(bind, &result);
            if amount < 1.0 {
                let def = super::super::super::controller_by_id(id).context("controller")?;
                let anchor = result
                    .control_anchor(bind, &joints, def)
                    .context("IK anchor")?;
                let frame_target = world.transform_point3(
                    matrix(&case["frames"][label][&ctrl]["matrix"])?
                        .w_axis
                        .truncate(),
                );
                ensure!(
                    anchor.distance(frame_target) < 1e-4,
                    "{id} {label} lost IK target"
                );
            }
            palettes.insert(
                format!("{id}-{label}"),
                joints.iter().map(Mat4::to_cols_array).collect::<Vec<_>>(),
            );
            for (i, joint) in joints.iter().enumerate() {
                let name = &bind.names[i];
                let entry = &case["frames"][label][name]["matrix"];
                if entry.is_null() {
                    continue;
                }
                let original = matrix(entry)?;
                if let Some(rest) = &reference_rest {
                    if label == "0.0" && matches!(name.as_str(), "arm_stretch.l" | "arm_stretch.r")
                    {
                        let source_rest = Mat3::from_mat4(matrix(&rest["bones"][name]["rest"])?);
                        let actual_rest = bind.bone_axes(i);
                        let source_pose = Mat3::from_mat4(original);
                        let actual_delta = Mat3::from_mat4(*joint);
                        let peak = |m: Mat3| {
                            m.to_cols_array()
                                .into_iter()
                                .map(f32::abs)
                                .fold(0., f32::max)
                        };
                        eprintln!(
                            "AXIS {id} {name} rest={} pose={} same_rest={} source_delta={} studio_delta={}",
                            peak(actual_rest - source_rest),
                            peak(actual_delta * actual_rest - source_pose),
                            peak(actual_delta * source_rest - source_pose),
                            peak(source_pose * source_rest.transpose() / scale - Mat3::IDENTITY),
                            peak(actual_delta / scale - Mat3::IDENTITY)
                        );
                    }
                }
                let original_head = world.transform_point3(original.w_axis.truncate());
                let head_error = joint
                    .transform_point3(bind.bone_head(i))
                    .distance(original_head);
                let rest_length = bind.bone_head(i).distance(bind.bone_tail(i)) / world.x_axis.x;
                let original_tail =
                    world.transform_point3(original.transform_point3(Vec3::Y * rest_length));
                let tail_error = joint
                    .transform_point3(bind.bone_tail(i))
                    .distance(original_tail);
                let actual = head_error.max(tail_error);
                if actual > peak.0 {
                    peak = (actual, name);
                }
                for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                    let actual_axis = joint.transform_vector3(bind.bone_axes(i) * axis);
                    let source_axis = original.transform_vector3(axis);
                    let error = (actual_axis - source_axis).abs().max_element();
                    if error > axes_peak.0 {
                        axes_peak = (error, name);
                    }
                }
            }
            let expected = points(&native.join(format!("{id}-{label}-lbs.bin")), body.len())?;
            let mut skin_peak = (0.0, 0);
            for (i, ((&point, row), reference)) in rest.iter().zip(&rows).zip(expected).enumerate()
            {
                let actual: Vec3 = row
                    .iter()
                    .map(|&(j, w)| joints[j].transform_point3(point) * w)
                    .sum();
                let error = actual.distance(reference);
                ensure!(error.is_finite());
                if error > skin_peak.0 {
                    skin_peak = (error, i);
                }
            }
            eprintln!("{id} {label}: endpoints {peak:?}, axes {axes_peak:?}, LBS {skin_peak:?}");
            failures += usize::from(peak.0 >= 1e-4 || axes_peak.0 >= 5e-4 || skin_peak.0 >= 1e-4);
        }
        if use_panel_state {
            ensure!(result.set_arp_fk_influence(bind, id, 0.5));
            let def = super::super::super::controller_by_id(id).context("controller")?;
            let chain = def.ik_chain.context("chain")?;
            let moved = target + Vec3::new(0.014, -0.009, 0.017);
            let angles = result.arp_fk_angles(id);
            let other = if id == "hand_l" { "hand_r" } else { "hand_l" };
            let other_control = result.arp_fk_influence(other);
            ensure!(result.edit_arp_ik(bind, id, |ik| {
                super::super::super::solve_two_bone_ik(
                    bind,
                    ik,
                    chain,
                    moved,
                    if limb == "hand" { Vec3::Y } else { -Vec3::Y },
                );
                true
            }));
            ensure!(result.arp_fk_influence(id) == Some(0.5) && result.arp_fk_angles(id) == angles);
            ensure!(result.arp_fk_influence(other) == other_control);
            let joints = compute_joint_matrices(bind, &result);
            ensure!(
                result
                    .control_anchor(bind, &joints, def)
                    .context("drag anchor")?
                    .distance(moved)
                    < 1e-4
            );
            let stretch = result.arp_stretch(end);
            let cursor = result.arp_foot_cursor(bind, id);
            let toes = result.arp_toe_rotation(bind, id);
            ensure!(result.edit_arp_ik(bind, id, |ik| {
                ik.reset_arp_ik(bind, chain, false);
                true
            }));
            ensure!(result.arp_fk_influence(id) == Some(0.5) && result.arp_fk_angles(id) == angles);
            ensure!(result.arp_stretch(end) == stretch);
            ensure!(
                result.arp_foot_cursor(bind, id) == cursor
                    && result.arp_toe_rotation(bind, id) == toes
            );
            let joints = compute_joint_matrices(bind, &result);
            let anchor = result
                .control_anchor(bind, &joints, def)
                .context("reset anchor")?;
            let reset = &case["reset_at_half"];
            let expected = if reset.is_null() {
                bind.bone_head(end) * scale
            } else {
                world.transform_point3(Vec3::from_array(serde_json::from_value(
                    reset["target"].clone(),
                )?))
            };
            ensure!(anchor.distance(expected) < 1e-4, "{id} reset control");
            if let Some(bones) = reset["bones"].as_object() {
                ensure!(bones.len() == 68);
                let mut peak = (0.0, "");
                for (name, source) in bones {
                    let i = bind.bone_index(name).with_context(|| name.clone())?;
                    let reference = matrix(source)?;
                    let head = joints[i].transform_point3(bind.bone_head(i));
                    let distance =
                        head.distance(world.transform_point3(reference.w_axis.truncate()));
                    if distance > peak.0 {
                        peak = (distance, name.as_str());
                    }
                }
                eprintln!("{id} 50% reset head peak {peak:?}");
                failures += usize::from(peak.0 >= 1e-4);
            }
        }
    }
    if let Some(path) = std::env::var_os("ARP_LIMB_BLEND_PALETTES") {
        let path = Path::new(&path);
        std::fs::create_dir(path)?;
        std::fs::write(path.join("bones.txt"), bind.names.join("\n"))?;
        for (label, matrices) in palettes {
            let bytes: Vec<_> = matrices
                .into_iter()
                .flatten()
                .flat_map(f32::to_le_bytes)
                .collect();
            std::fs::write(path.join(format!("{label}.bin")), bytes)?;
        }
    }
    ensure!(
        failures == 0,
        "{failures} frames exceed endpoint, axis or vertex tolerance"
    );
    Ok(())
}
