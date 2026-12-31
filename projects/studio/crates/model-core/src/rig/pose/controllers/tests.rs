use super::*;
use crate::skeleton::{DraftSkeleton, RigStatus, SkeletonBone};

#[test]
#[ignore = "requires an isolated annotated ARP model and ARP_HAND_MATRICES"]
fn hand_controller_matrices() -> anyhow::Result<()> {
    let output = std::env::var("ARP_HAND_MATRICES")?;
    let path = crate::runtime::test_model_path()?;
    let mut loaded = crate::loader::load_glb(&path)?;
    crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?;
    let bind = RigBind::build(&loaded.skeleton);
    let mut cases = std::collections::BTreeMap::new();
    for side in 0..2 {
        for digit in 0..7 {
            for step in 1..=4 {
                let amount = step as f32 / 4.0;
                let mut values = ControllerValues::default();
                match digit {
                    5 => values.finger_curl[side] = [amount; 5],
                    6 => values.thumb_opposition[side] = amount,
                    _ => values.finger_curl[side][digit] = amount,
                }
                let mut pose = PoseState::rest(bind.bone_count());
                apply_finger_controllers(&bind, &mut pose, &values);
                let matrices = compute_joint_matrices(&bind, &pose);
                assert!(matrices.iter().all(|m| m.is_finite()));
                let mut row = std::collections::BTreeMap::new();
                for bone in &loaded.skeleton.bones {
                    let m = matrices[bind.bone_index(&bone.name).unwrap()];
                    row.insert(&bone.name, m.to_cols_array());
                }
                cases.insert(format!("{side}-{digit}-{step}"), row);
            }
        }
    }
    std::fs::write(output, serde_json::to_vec(&cases)?)?;
    Ok(())
}

fn bone(name: &str, parent: Option<&str>, head: Vec3) -> SkeletonBone {
    SkeletonBone {
        name: name.to_string(),
        parent: parent.map(str::to_string),
        head,
        tail: head + Vec3::new(0.0, 0.0, 0.15),
        deform: true,
        axes: Mat3::IDENTITY,
    }
}

fn bind_of(bones: Vec<SkeletonBone>) -> RigBind {
    RigBind::build(&DraftSkeleton {
        status: RigStatus::Draft,
        bones,
        character_height: 1.7,
    })
}

fn layout(id: &'static str, form: ControllerForm) -> ControllerLayout {
    ControllerLayout {
        id,
        def: controller_by_id(id).expect("controller"),
        form,
    }
}

#[test]
fn controller_table_is_unique_and_split() {
    let mut ids: Vec<&str> = CONTROLLERS.iter().map(|def| def.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 30);
    assert_eq!(controllers_in_group(ControllerGroup::Body).count(), 13);
    assert_eq!(controllers_in_group(ControllerGroup::Face).count(), 7);
    assert_eq!(controllers_in_group(ControllerGroup::Hand).count(), 10);
    assert_eq!(
        finger_slot(controller_by_id("index_l").expect("index_l")),
        Some((0, 1))
    );
    assert_eq!(
        finger_slot(controller_by_id("thumb_r").expect("thumb_r")),
        Some((1, 0))
    );
    assert_eq!(finger_slot(controller_by_id("head").expect("head")), None);
    assert_eq!(controller_by_id("spine_01").expect("spine_01").bone, "spine_01.x");
    assert_eq!(controller_by_id("spine_02").expect("spine_02").bone, "spine_02.x");
    assert_eq!(controller_by_id("chest").expect("chest").bone, "spine_03.x");
    for def in &CONTROLLERS {
        assert!(
            crate::config::BoneName::parse(def.bone).is_some() || def.bone.contains('.'),
            "{} drives an unknown bone",
            def.id
        );
        assert_eq!(controller_by_id(def.id).map(|other| other.id), Some(def.id));
    }
}

#[test]
fn hit_test_ring_boundary_beats_interior_and_misses_outside() {
    let layouts = vec![layout(
        "cog",
        ControllerForm::Ring {
            center: [640.0, 640.0],
            rx: 22.0,
            ry: 22.0,
            thickness: 2.2,
        },
    )];
    assert_eq!(
        hit_test_controllers(&layouts, [662.0, 640.0], 1.0),
        Some("cog")
    );
    assert_eq!(
        hit_test_controllers(&layouts, [640.0, 640.0], 1.0),
        Some("cog")
    );
    assert_eq!(hit_test_controllers(&layouts, [700.0, 640.0], 1.0), None);
    // A round ring on screen has an x radius of 22/aspect reference pixels.
    assert_eq!(
        hit_test_controllers(&layouts, [651.0, 640.0], 2.0),
        Some("cog")
    );
    assert_eq!(hit_test_controllers(&layouts, [662.0, 640.0], 2.0), None);
}

#[test]
fn gizmo_hit_test_ring_and_arrows() {
    let layouts = vec![layout(
        "root",
        ControllerForm::Ellipse {
            center: [600.0, 600.0],
            rx: 80.0,
            ry: 16.0,
            thickness: 2.3,
        },
    )];
    assert_eq!(
        hit_test_gizmo(&layouts, "root", [660.0, 600.0], 1.0),
        Some(GizmoHit::Rotate)
    );
    assert_eq!(
        hit_test_gizmo(&layouts, "root", [680.0, 600.0], 1.0),
        Some(GizmoHit::MoveRight)
    );
    assert_eq!(
        hit_test_gizmo(&layouts, "root", [600.0, 520.0], 1.0),
        Some(GizmoHit::MoveUp)
    );
    let layouts = vec![layout(
        "chest",
        ControllerForm::Ring {
            center: [300.0, 300.0],
            rx: 24.0,
            ry: 24.0,
            thickness: 2.2,
        },
    )];
    assert_eq!(
        hit_test_gizmo(&layouts, "chest", [360.0, 300.0], 1.0),
        Some(GizmoHit::Rotate)
    );
    assert_eq!(hit_test_gizmo(&layouts, "chest", [380.0, 300.0], 1.0), None);
    assert_eq!(hit_test_gizmo(&layouts, "chest", [300.0, 220.0], 1.0), None);
}

#[test]
fn face_controllers_write_probe_verified_signs() {
    let bind = bind_of(vec![
        bone("jaw", None, Vec3::new(0.0, -0.25, 5.82)),
        bone("eye_l", None, Vec3::new(0.16, -0.27, 5.96)),
        bone("eye_r", None, Vec3::new(-0.157, -0.27, 5.96)),
        bone("lid_upper_l", None, Vec3::new(0.16, -0.28, 6.05)),
        bone("lid_upper_r", None, Vec3::new(-0.157, -0.28, 6.05)),
        bone("brow_l", None, Vec3::new(0.16, -0.26, 6.25)),
        bone("brow_r", None, Vec3::new(-0.157, -0.26, 6.25)),
    ]);
    let mut pose = PoseState::rest(bind.bone_count());
    let values = ControllerValues {
        jaw: 1.0,
        blink_l: 1.0,
        blink_r: 1.0,
        brow_l: 1.0,
        brow_r: 1.0,
        gaze_l: [0.0, 0.0],
        gaze_r: [0.0, 0.0],
        ..ControllerValues::default()
    };
    apply_face_controllers(&bind, &mut pose, &values);
    let idx = |name: &str| bind.bone_index(name).expect("bone");
    assert_eq!(pose.axis_degrees(idx("jaw"))[0], -20.0);
    assert_eq!(pose.translation(idx("jaw")), Vec3::new(0.0, -0.05, -0.01));
    assert_eq!(pose.axis_degrees(idx("lid_upper_l"))[1], 52.0);
    assert_eq!(pose.axis_degrees(idx("lid_upper_r"))[1], -52.0);
    assert_eq!(pose.axis_degrees(idx("brow_l"))[0], 25.0);
    assert_eq!(pose.axis_degrees(idx("brow_r"))[0], -25.0);

    // Gaze: +yaw looks toward character-left (+X, screen right from the
    // front view); +pitch looks down (-Z in SHA).
    let values = ControllerValues {
        gaze_l: [1.0, 0.0],
        gaze_r: [0.0, 1.0],
        ..values
    };
    apply_face_controllers(&bind, &mut pose, &values);
    let forward = |name: &str| bind.world_rotation(idx(name), &pose) * Vec3::new(0.0, -1.0, 0.0);
    let left_eye = forward("eye_l");
    assert!(
        left_eye.x > 0.4,
        "yaw should turn forward toward +X: {left_eye:?}"
    );
    let right_eye = forward("eye_r");
    assert!(
        right_eye.z < -0.3,
        "downward pitch should tilt forward toward -Z: {right_eye:?}"
    );

    // Zero restores every edited channel.
    apply_face_controllers(&bind, &mut pose, &ControllerValues::default());
    for name in [
        "jaw",
        "eye_l",
        "eye_r",
        "lid_upper_l",
        "lid_upper_r",
        "brow_l",
        "brow_r",
    ] {
        let angles = pose.axis_degrees(idx(name));
        assert!(
            angles.iter().all(|value| value.abs() < 1e-4),
            "{name}: {angles:?}"
        );
    }
    assert_eq!(pose.translation(idx("jaw")), Vec3::ZERO);
}

#[test]
fn two_bone_ik_reaches_target_and_clamps_reach() {
    let bind = bind_of(vec![
        bone("upper_arm_l", None, Vec3::new(0.0, 0.0, 1.0)),
        bone("forearm_l", Some("upper_arm_l"), Vec3::new(0.0, 0.0, 0.6)),
        bone("hand_l", Some("forearm_l"), Vec3::new(0.0, 0.0, 0.2)),
    ]);
    let chain = ["upper_arm_l", "forearm_l", "hand_l"];
    let mut pose = PoseState::rest(bind.bone_count());
    let target = Vec3::new(0.15, 0.0, 0.75);
    solve_two_bone_ik(&bind, &mut pose, chain, target, Vec3::new(0.0, 1.0, 0.0));
    let end = ik_end_position(&bind, &pose, chain).expect("end");
    assert!(
        (end - target).length() < 1e-3,
        "end {end:?} should reach {target:?}"
    );

    // A straight initial chain bends through default_pole.
    let mut pose = PoseState::rest(bind.bone_count());
    solve_two_bone_ik(
        &bind,
        &mut pose,
        chain,
        Vec3::new(0.0, 0.0, 0.5),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let mid = bind.bone_index("forearm_l").expect("mid");
    let joints = compute_joint_matrices(&bind, &pose);
    let elbow = joints[mid].transform_point3(bind.bone_head(mid));
    assert!(
        elbow.y > 0.05,
        "elbow should bend toward the +Y pole: {elbow:?}"
    );

    // Out-of-reach targets clamp to the chain length (0.796 of 0.8).
    let mut pose = PoseState::rest(bind.bone_count());
    solve_two_bone_ik(
        &bind,
        &mut pose,
        chain,
        Vec3::new(0.0, 0.0, 4.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let end = ik_end_position(&bind, &pose, chain).expect("end");
    assert!(
        (end - Vec3::new(0.0, 0.0, 1.796)).length() < 0.02,
        "clamped end: {end:?}"
    );
}

// Blender 5.2.3 / ARP 3.78.46 after _set_inverse. Neutral c_traj, default
// Child Of. Only use rest and location channels to generate the world target.
fn control_target(case: &serde_json::Value, step: usize) -> Vec3 {
    control_position(case, serde_json::from_value(case["inputs"][step].clone()).unwrap())
}

fn control_position(case: &serde_json::Value, input: [f32; 3]) -> Vec3 {
    let matrix: [[f32; 4]; 3] = serde_json::from_value(case["control"].clone()).unwrap();
    Vec3::from_array(matrix.map(|[x, y, z, t]| t + x * input[0] + y * input[1] + z * input[2]))
}
fn drive_arp_frame(bind: &RigBind, pose: &mut PoseState, case: &serde_json::Value, step: usize, scale: f32, chain: [&str; 3]) {
    solve_two_bone_ik(bind, pose, chain, control_target(case, step) * scale, Vec3::Y);
    for (index, basis, channel) in [(5, "control", "rotations"), (0, "shoulder", "shoulders")] {
        let rows: [[f32; 3]; 3] = serde_json::from_value(case[channel][step].clone()).unwrap();
        let local = Mat3::from_cols_array_2d(&rows).transpose();
        if local == Mat3::IDENTITY { continue; }
        let rows: [[f32; 4]; 3] = serde_json::from_value(case[basis].clone()).unwrap();
        let axes = Mat3::from_cols_array_2d(&rows.map(|[x,y,z,_]| [x,y,z])).transpose();
        let i = bind.bone_index(case["names"][index].as_str().unwrap()).unwrap();
        let before = pose.clone();
        if index == 5 {
            pose.rotate_arp_local(bind, i, local);
        } else {
            pose.apply_world_delta(bind, i, axes * local * axes.transpose());
        }
        pose.update_arp_rotation(bind, &before, i);
    }
}

#[test]
fn arp_cog_and_global_reset_independently() {
    let bind = bind_of(vec![bone("root.x", None, Vec3::Z)]);
    let mut pose = PoseState::rest(1);
    let shift = Vec3::new(0.02, 0.05, -0.15);
    pose.apply_arp_cog(&bind, shift, Mat3::from_rotation_x(0.25));
    let cog = pose.clone();
    pose.translations[0] += Vec3::X;
    let before = pose.clone();
    pose.apply_world_delta(&bind, 0, Mat3::from_rotation_z(0.35));
    pose.update_arp_rotation(&bind, &before, 0);
    let mut only_global = pose.clone();
    only_global.reset_arp_body(&bind, "cog", false);
    only_global.reset_arp_body(&bind, "cog", true);
    let global = compute_joint_matrices(&bind, &only_global)[0];
    assert!(global.transform_point3(Vec3::ZERO).abs_diff_eq(Vec3::X, 1e-5));
    only_global.set_arp_root_scale(&bind, 0.8);
    assert!(compute_joint_matrices(&bind, &only_global)[0].transform_point3(Vec3::Z)
        .abs_diff_eq(Vec3::X + Vec3::Z * 0.8, 1e-5));
    only_global.set_arp_root_scale(&bind, 1.0);
    assert!(Mat3::from_mat4(compute_joint_matrices(&bind, &only_global)[0]).abs_diff_eq(Mat3::from_rotation_z(0.35), 1e-5));
    pose.reset_arp_body(&bind, "root", true);
    pose.reset_arp_body(&bind, "root", false);
    assert!(compute_joint_matrices(&bind, &pose)[0].abs_diff_eq(compute_joint_matrices(&bind, &cog)[0], 1e-5));
}

#[test]
fn trajectory_composes_about_origin_after_cog_motion() {
    let bind = bind_of(vec![bone("root.x", None, Vec3::new(0.27, -0.16, 1.13))]);
    let mut pose = PoseState::rest(1);
    pose.apply_arp_cog(&bind, Vec3::new(0.03, 0.1, -0.2), Mat3::from_rotation_x(0.23));
    let cog = compute_joint_matrices(&bind, &pose)[0];
    let shift = Vec3::new(0.2, -0.1, 0.3);
    pose.translations[0] += shift;
    let before = pose.clone();
    pose.rotate_arp_root_local(&bind, Mat3::from_rotation_z(0.35));
    pose.update_arp_rotation(&bind, &before, 0);
    for scale in [0.8, 1.15, 0.9, 1.0] {
        pose.set_arp_root_scale(&bind, scale);
        let expected = glam::Mat4::from_translation(shift) * glam::Mat4::from_rotation_z(0.35)
            * glam::Mat4::from_scale(Vec3::splat(scale)) * cog;
        let joints = compute_joint_matrices(&bind, &pose);
        assert!(joints[0].abs_diff_eq(expected, 1e-5));
        let root = controller_by_id("root").unwrap();
        assert!(pose.control_anchor(&bind, &joints, root).unwrap().abs_diff_eq(shift, 1e-5));
    }
    pose.reset_arp_body(&bind, "root", false);
    pose.reset_arp_body(&bind, "root", true);
    assert!(compute_joint_matrices(&bind, &pose)[0].abs_diff_eq(cog, 1e-5));
}

fn check_stretch_controls(bind: &RigBind, chain: [&str; 3]) {
    let def = controllers_in_group(ControllerGroup::Body)
        .find(|def| def.ik_chain == Some(chain)).unwrap();
    let [root, mid, end] = chain.map(|name| bind.bone_index(name).unwrap());
    let mut pose = PoseState::rest(bind.bone_count());
    let rest = bind.world_rotation(end, &pose);
    let origin = bind.bone_head(end);
    let pole = if chain[2].starts_with("hand.") { Vec3::Y } else { -Vec3::Y };
    let reach = origin - bind.bone_head(root);
    let mut target = origin + reach * 0.3;
    solve_two_bone_ik(bind, &mut pose, chain, target, pole);
    for value in [0.25, 0.5, 0.75, 1.0, 0.0, 1.0] {
        pose.change_arp_stretch(bind, chain, 1.0, value);
        assert_eq!(pose.arp_stretch(end), Some((1.0, value)));
        let control = ik_end_position(bind, &pose, chain).unwrap();
        let joints = compute_joint_matrices(bind, &pose);
        let handle = pose.control_anchor(bind, &joints, def).unwrap();
        assert!(handle.distance(target) < 1e-4, "{chain:?} handle drift at {value}");
        if value == 0.0 {
            assert!(handle.distance(joints[end].transform_point3(origin)) > reach.length() * 0.1);
        }
        assert!(control.distance(target) < 1e-4, "{chain:?} {value}: {control} vs {target}");
        if value == 1.0 { assert!(pose.limb_lengths[root] > 1.0); }
        target = control + Vec3::Y * reach.length() * 0.01;
        solve_two_bone_ik(bind, &mut pose, chain, target, pole);
    }
    for length in [0.85, 1.12, 1.2, 1.0] {
        pose.change_arp_stretch(bind, chain, length, 1.0);
        assert_eq!(pose.arp_stretch(end), Some((length, 1.0)));
        assert!(ik_end_position(bind, &pose, chain).unwrap().distance(target) < 1e-4);
    }
    let before = pose.clone();
    pose.rotate_arp_local(bind, end, Mat3::from_rotation_x(0.25));
    pose.update_arp_rotation(bind, &before, end);
    let rotated = bind.world_rotation(end, &pose) * pose.ik_offset(end).1;
    let mut moved = pose.clone();
    moved.reset_arp_ik(bind, chain, false);
    let restored = ik_end_position(bind, &moved, chain).unwrap();
    assert!(restored.distance(origin) < 1e-4, "{chain:?}: {restored} vs {origin}");
    assert!((bind.world_rotation(end, &moved) * moved.ik_offset(end).1).abs_diff_eq(rotated, 1e-4));
    pose.reset_arp_ik(bind, chain, true);
    assert!(ik_end_position(bind, &pose, chain).unwrap().distance(target) < 1e-4);
    let axes = bind.world_rotation(end, &pose) * pose.ik_offset(end).1;
    assert!(axes.abs_diff_eq(rest, 1e-4), "{chain:?} {axes:?} vs {rest:?}");
    pose.reset_arp_ik(bind, chain, false);
    assert!(ik_end_position(bind, &pose, chain).unwrap().distance(origin) < 1e-4);
    assert_eq!(pose.arp_stretch(end), Some((1.0, 1.0)));
    for i in [root, bind.parent_index[mid].unwrap(), mid, bind.parent_index[end].unwrap()] {
        assert!((pose.limb_lengths[i] - 1.0).abs() < 1e-4, "{chain:?} {i}: {}", pose.limb_lengths[i]);
    }
    pose.reset_all();
    assert_eq!(pose.arp_stretch(end), Some((1.0, 0.0)));
    if def.id.starts_with("hand_") {
        let side = usize::from(def.id == "hand_r");
        let other = if side == 0 { "hand_r" } else { "hand_l" };
        assert!(pose.set_arp_arm_twist(other, -0.2, 0.05));
        assert!(pose.set_arp_arm_twist(def.id, 0.0, -0.12));
        assert!(pose.set_arp_stretch_influence(end, 0.85, 0.375));
        solve_two_bone_ik(bind, &mut pose, chain, target, pole);
        let original = compute_joint_matrices(bind, &pose);
        for angle in [0.43, -0.43, 0.0] {
            pose.change_arp_ik_twist(bind, def.id, angle);
            assert_eq!(pose.arm_twist_offset[side], -0.12);
            assert_eq!(pose.arp_ik_twist(other), Some(-0.2));
            assert_eq!(pose.arp_stretch(end), Some((0.85, 0.375)));
            assert!(ik_end_position(bind, &pose, chain).unwrap().distance(target) < 1e-4);
        }
        let restored = compute_joint_matrices(bind, &pose);
        assert!(original.iter().zip(restored).all(|(a, b)| a.abs_diff_eq(b, 1e-4)));
    }
}

#[test]
#[ignore = "requires isolated ARP character and landmarks"]
fn arp_stretch_on_loaded_character() -> anyhow::Result<()> {
    let path = crate::runtime::test_model_path()?;
    let mut loaded = crate::loader::load_glb(&path)?;
    crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?;
    let bind = RigBind::build(&loaded.skeleton);
    for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
        check_stretch_controls(&bind, controller_by_id(id).unwrap().ik_chain.unwrap());
    }
    Ok(())
}

#[test]
fn fk_joint_rotation_is_independent_of_root_scale() {
    let mut bones = vec![
        bone("root.x", None, Vec3::Z),
        bone("thigh_twist.l", Some("root.x"), Vec3::new(0.1, 0.0, 0.9)),
        bone("thigh_stretch.l", Some("thigh_twist.l"), Vec3::new(0.1, 0.0, 0.9)),
        bone("leg_stretch.l", Some("thigh_stretch.l"), Vec3::new(0.1, -0.04, 0.5)),
        bone("leg_twist.l", Some("leg_stretch.l"), Vec3::new(0.1, -0.04, 0.5)),
        bone("foot.l", Some("leg_twist.l"), Vec3::new(0.1, 0.0, 0.1)),
    ];
    let incomplete = bind_of(bones.clone());
    let mut missing_toe = PoseState::rest(incomplete.bone_count());
    let before = missing_toe.clone();
    assert!(!missing_toe.match_arp_fk(&incomplete, "foot_l"));
    assert!(missing_toe == before);
    bones.push(bone("toes_01.l", Some("foot.l"), Vec3::new(0.1, -0.12, 0.05)));
    let bind = bind_of(bones);
    let angles = [Vec3::new(0.19, -0.12, 0.23), Vec3::X * 0.48, Vec3::Y * -0.21];
    let mut neutral = PoseState::rest(bind.bone_count());
    let mut matched = neutral.clone();
    let chain = controller_by_id("foot_l").unwrap().ik_chain.unwrap();
    let target = Vec3::new(0.13, -0.07, 0.21);
    let end = bind.bone_index("foot.l").unwrap();
    assert!(matched.set_arp_stretch_influence(end, 1.12, 0.0));
    assert!(matched.solve_arp_limb(&bind, "foot_l", target, Mat3::IDENTITY, None));
    assert!(matched.match_arp_fk(&bind, "foot_l"));
    assert_eq!(matched.arp_fk_length("foot_l"), Some(1.12));
    assert!(!matched.match_arp_fk(&bind, "foot_l"));
    assert!(matched.switch_arp_fk(&bind, "foot_l", false));
    assert!(ik_end_position(&bind, &matched, chain).unwrap().distance(target) < 1e-4);
    assert!(matched.switch_arp_fk(&bind, "foot_l", true));
    assert_eq!(matched.arp_fk_length("foot_l"), Some(1.12));
    assert!(matched.match_arp_ik(&bind, "foot_l"));
    assert!(!matched.arp_fk_active("foot_l"));
    assert_eq!(matched.arp_stretch(end), Some((1.12, 0.0)));
    assert!(!matched.match_arp_ik(&bind, "foot_l"));
    matched.reset_all();
    assert_eq!(matched.arp_fk_length("foot_l"), Some(1.0));
    assert!(neutral.switch_arp_fk(&bind, "foot_l", true));
    assert!(neutral.change_arp_fk_angles(&bind, "foot_l", angles));
    for scale in [0.8, 1.15] {
        let mut expected = neutral.clone();
        expected.set_arp_root_scale(&bind, scale);
        let mut actual = PoseState::rest(bind.bone_count());
        actual.set_arp_root_scale(&bind, scale);
        assert!(actual.switch_arp_fk(&bind, "foot_l", true));
        assert!(actual.change_arp_fk_angles(&bind, "foot_l", angles));
        let expected = compute_joint_matrices(&bind, &expected);
        for (a, b) in compute_joint_matrices(&bind, &actual).iter().zip(expected) {
            assert!(a.abs_diff_eq(b, 1e-5));
        }
    }
}

#[test]
fn arp_ik_translation_matches_blender() {
    let data: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../../../../assets/arp/ik_translation_fixture.json"
    )).unwrap();
    let column = |v: &serde_json::Value, i: usize| {
        Vec3::from_array(std::array::from_fn(|j| v[j][i].as_f64().unwrap() as f32))
    };
    let axes = |v: &serde_json::Value| Mat3::from_cols(column(v, 0), column(v, 1), column(v, 2));
    for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
        let chain = controller_by_id(id).unwrap().ik_chain.unwrap();
        let names: Vec<_> = data[id]["names"].as_array().unwrap().iter()
            .map(|n| n.as_str().unwrap()).collect();
        assert_eq!(names.len(), 6);
        let bind = bind_of(names.iter().enumerate().map(|(i, &name)| {
            let matrix = &data[id]["rest"][i];
            let mut joint = bone(name, i.checked_sub(1).map(|j| names[j]), column(matrix, 3));
            joint.axes = axes(matrix);
            if i == 5 {
                joint.tail = Vec3::from_array(serde_json::from_value(data[id]["tail"].clone()).unwrap());
            }
            joint
        }).collect());
        check_stretch_controls(&bind, chain);
        let mut worst_axis = 0.0_f32;
        let frames = data[id]["frames"].as_array().unwrap();
        assert_eq!(frames.len(), if id.starts_with("hand") { 11 } else { 10 });
        let mut worst = 0.0_f32;
        for (step, frame) in frames.iter().enumerate() {
            let mut pose = PoseState::rest(6);
            drive_arp_frame(&bind, &mut pose, &data[id], step, 1.0, chain);
            let joints = compute_joint_matrices(&bind, &pose);
            for (i, name) in names.iter().enumerate().skip(1) {
                let got = joints[i].transform_point3(bind.bone_head(i));
                let error = got.distance(column(&frame[i], 3));
                let axis = (bind.world_rotation(i, &pose) - axes(&frame[i])).to_cols_array()
                    .into_iter().map(f32::abs).fold(0.0_f32, f32::max);
                assert!(axis < 0.001 && error < 0.0001, "{name} frame {step}: axis {axis}, position {error}");
                worst_axis = worst_axis.max(axis);
                worst = worst.max(error);
            }
        }
        eprintln!("{id}: max joint position error {worst}, axis {worst_axis}");
    }
}

#[test]
#[ignore = "requires isolated Petite workspace with combined dental regions"]
fn combined_dental_follows_cog() -> anyhow::Result<()> {
    let path = crate::runtime::test_model_path()?;
    let mut loaded = crate::loader::load_glb(&path)?;
    crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?;
    let bind = RigBind::build(&loaded.skeleton);
    let mut pose = PoseState::rest(bind.bone_count());
    pose.apply_arp_cog(&bind, Vec3::new(0., 0.1, -0.25), Mat3::IDENTITY);
    let mats = compute_joint_matrices(&bind, &pose);
    let head = mats[bind.bone_index("head.x").unwrap()];
    let mut count = 0;
    let mut worst = 0f32;
    for region in &loaded.face_options.regions {
        let p = loaded.parts.iter().find(|p| p.source_node == region.node && p.primitive == region.primitive).unwrap();
        let mut joints = std::collections::BTreeSet::new();
        for &i in &region.vertices {
            let v = &loaded.vertices[p.vertex_start + i as usize];
            let a = crate::face_bones::glb_point_to_sha(Vec3::from_array(v.position));
            let mut b = Vec3::ZERO;
            for (j, w) in v.joints.into_iter().zip(v.weights) {
                if w > 0. {
                    joints.insert(&bind.names[j as usize]);
                    b += mats[j as usize].transform_point3(a) * w;
                }
            }
            worst = worst.max(b.distance(head.transform_point3(a)));
            count += 1;
        }
        eprintln!("{} {:?} {}", region.kind, joints, region.vertices.len());
    }
    eprintln!("dental max deviation mm {}", worst * 1000.);
    assert_eq!(count, 83691);
    assert!(worst < 1e-5);
    Ok(())
}

#[test]
#[ignore = "requires isolated Petite-01-game workspace with hand landmarks"]
fn audit_arm_skin() -> anyhow::Result<()> {
    let path = crate::runtime::test_model_path()?;
    let mut loaded = crate::loader::load_glb(&path)?;
    crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?;
    let bind = RigBind::build(&loaded.skeleton);
    let part = loaded.parts.iter().find(|p| p.is_body).unwrap();
    assert_eq!(part.vertex_count, 70241);
    assert_eq!(loaded.full_skin.range(..part.vertex_count).filter(|(_, row)| row.len() > 4).count(), 5669);
    assert_eq!(loaded.full_skin.values().map(Vec::len).max(), Some(8));
    for (id, axis) in [("hand_l", Vec3::X), ("hand_r", -Vec3::X)] {
        let mut pose = PoseState::rest(bind.bone_count());
        let chain = controller_by_id(id).unwrap().ik_chain.unwrap();
        let [a, b, c] = chain.map(|n| bind.bone_head(bind.bone_index(n).unwrap()));
        let target = a + axis * (a.distance(b) + b.distance(c));
        solve_two_bone_ik(&bind, &mut pose, chain, target, Vec3::Y);
        let mats = compute_joint_matrices(&bind, &pose);
        assert!(mats[bind.bone_index(chain[2]).unwrap()].transform_point3(c).distance(target) < 0.001);
        let point = |i: u32| {
            let v = &loaded.vertices[i as usize];
            let p = crate::face_bones::glb_point_to_sha(Vec3::from_array(v.position));
            let mut d = Vec3::ZERO;
            if let Some(row) = loaded.full_skin.get(&(i as usize - part.vertex_start)) {
                for &(j, w) in row { d += (mats[j].transform_point3(p) - p) * w; }
            } else {
                for (&j, &w) in v.joints.iter().zip(&v.weights) {
                    if w > 0.0 { d += (mats[j as usize].transform_point3(p) - p) * w; }
                }
            }
            assert!(d.is_finite());
            (p, p + d)
        };
        let mut face = 0.0_f32;
        let mut shoulder = 0.0_f32;
        let indices = &loaded.indices[part.index_start..part.index_start + part.index_count];
        for t in indices.chunks_exact(3) {
            for i in 0..3 {
                let (p, q) = point(t[i]);
                let (r, s) = point(t[(i + 1) % 3]);
                if p.z > a.z + 0.1 && p.x.abs() < 0.1 {
                    face = face.max(p.distance(q));
                }
                if p.distance(a) < 0.14 {
                    shoulder = shoulder.max(q.distance(s) - p.distance(r));
                }
            }
        }
        if let Some(dir) = std::env::var_os("ARP_POSE_AUDIT_DIR") {
            let matrices: std::collections::BTreeMap<_, _> = bind.names.iter().zip(&mats)
                .map(|(name, m)| (name, m.to_cols_array_2d())).collect();
            let path = std::path::PathBuf::from(dir).join(format!("{id}.json"));
            std::fs::write(path, serde_json::to_vec(&(a.to_array(), matrices))?)?;
        }
        eprintln!("{id} face={face} shoulder={shoulder}");
        assert!(face <= 0.00001, "{id}: face moved by {face}");
        // Blender ARP 3.78.46, untruncated PSEUDO_VOXELS Sharp 7.
        // Fitted body + Sand track shorts + Sand crop top, selected together.
        let expected = if id == "hand_l" { 0.0089272 } else { 0.0095413 };
        assert!((shoulder - expected).abs() < 0.00001, "{id}: {shoulder}");
    }
    Ok(())
}

#[test]
#[ignore = "requires the nren-12_preview audit workspace with both hand annotations"]
fn arp_ik_on_loaded_character() -> anyhow::Result<()> {
    let path = crate::runtime::test_model_path()?;
    let mut loaded = crate::loader::load_glb(&path)?;
    crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?;
    let bind = RigBind::build(&loaded.skeleton);
    let data: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../../../../assets/arp/ik_translation_fixture.json"
    ))?;
    let scale = data["world_scale"].as_f64().unwrap() as f32;
    let column = |v: &serde_json::Value, i: usize| {
        Vec3::from_array(std::array::from_fn(|j| v[j][i].as_f64().unwrap() as f32))
            * if i == 3 { scale } else { 1.0 }
    };
    let mut worst = 0.0_f32;
    let mut angle = 0.0_f32;
    for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
        let chain = controller_by_id(id).unwrap().ik_chain.unwrap();
        let case = &data[id];
        let mut pose = PoseState::rest(bind.bone_count());
        let toes = bind.bone_index(&format!("toes_01.{}", id.chars().last().unwrap()));
        let toe_rest = toes.map(|i| bind.world_rotation(i, &pose));
        // Release outside reach, start a new drag, then return to neutral.
        let count = case["frames"].as_array().unwrap().len();
        for step in (0..7).chain([6, 3, 0]).chain(7..count) {
            let frame = &case["frames"][step];
            let target = control_target(case, step) * scale;
            if step >= 7 { pose.reset_all(); }
            drive_arp_frame(&bind, &mut pose, case, step, scale, chain);
            let control = ik_end_position(&bind, &pose, chain).unwrap();
            assert!(control.distance(target) / scale < 0.0001, "{id} {step}: {control} vs {target}");
            if id.starts_with("foot") && step < 7 {
                assert!(bind.world_rotation(toes.unwrap(), &pose).abs_diff_eq(toe_rest.unwrap(), 0.001));
            }
            let joints = compute_joint_matrices(&bind, &pose);
            for j in 1..=5 {
                let i = bind.bone_index(case["names"][j].as_str().unwrap()).unwrap();
                let got = joints[i].transform_point3(bind.bone_head(i));
                let rotation = bind.world_rotation(i, &pose);
                assert!(got.is_finite() && rotation.is_finite());
                worst = worst.max(got.distance(column(&frame[j], 3)) / scale);
                for k in 0..3 {
                    angle = angle.max(rotation.col(k).distance(column(&frame[j], k)));
                }
            }
        }
    }
    eprintln!("loaded {} joints, max position {worst}, axis vector {angle}", bind.bone_count());
    assert!(worst < 0.0001 && angle < 0.001);
    Ok(())
}

// Compare the entire ARP deform palette on identical runtime vertices/weights.
// This isolates pose differences from automatic weight assignment differences.
#[test]
#[ignore = "requires ARP_POSE_CAPTURE from pose-foot-ten.json and its dump.json"]
fn arp_foot_roll_params_match_blender() -> anyhow::Result<()> {
    use crate::arp::body_markers::BodyMarkers;
    use crate::arp::body_source::default_options;
    use crate::arp::foot_roll;
    use crate::arp::pipeline::build_rig;
    let capture_path = std::env::var("ARP_POSE_CAPTURE")?;
    let capture: serde_json::Value = serde_json::from_slice(&std::fs::read(&capture_path)?)?;
    let dump: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::path::Path::new(&capture_path).with_file_name("dump.json"),
    )?)?;
    let mut markers = BodyMarkers::new();
    for (name, value) in dump["auto_markers"].as_object().unwrap() {
        markers.insert(name.clone(), Vec3::from_array(serde_json::from_value(value.clone())?));
    }
    let foot_dir = [
        Vec3::from_array(serde_json::from_value(dump["foot_dir"]["left"].clone())?),
        Vec3::from_array(serde_json::from_value(dump["foot_dir"]["right"].clone())?),
    ];
    let scale = dump["rig_scale"].as_f64().unwrap() as f32;
    let options = default_options(true, scale);
    let rig = build_rig(&markers, foot_dir, &options).unwrap();
    let matrix = |v: &serde_json::Value| {
        let mut rows: [[f32; 4]; 4] = serde_json::from_value(v.clone()).unwrap();
        for row in &mut rows[..3] { row[3] *= scale; }
        glam::Mat4::from_cols_array_2d(&rows).transpose()
    };
    for side in ["l", "r"] {
        let generated = foot_roll::from_rig(&rig, scale, side).unwrap();
        for (pivot, stem, bank) in [
            (generated.banks[0], "foot_bank_01", true),
            (generated.banks[1], "foot_bank_02", true),
            (generated.heel, "foot_heel", false),
            (generated.tip, "toes_end", false),
        ] {
            let name = format!("{stem}.{side}");
            let b = &capture["bones"][&name];
            let rest = matrix(&b["rest"]);
            let c = &b["constraints"][0];
            let limit = &b["constraints"][1];
            let (src, dst, axis) = if bank {
                ("z", "y", rest.y_axis.truncate())
            } else {
                ("x", "x", rest.x_axis.truncate())
            };
            let range = |node: &serde_json::Value, prefix: &str, suffix: &str| {
                ["min", "max"].map(|k| node[format!("{prefix}{k}_{suffix}")].as_f64().unwrap() as f32)
            };
            let input = range(c, "from_", src);
            let output = range(c, "to_", &format!("{dst}_rot"));
            let limits = range(limit, "", dst);
            let check = |field: &str, got: f32, want: f32| {
                assert!((got - want).abs() < 1e-4, "{name} {field}: {got} vs {want}");
            };
            for k in 0..3 {
                check(&format!("center{k}"), pivot.center[k], rest.w_axis[k]);
                check(&format!("axis{k}"), pivot.axis[k], axis[k]);
            }
            for k in 0..2 {
                check(&format!("input{k}"), pivot.input[k], input[k]);
                check(&format!("output{k}"), pivot.output[k], output[k]);
                check(&format!("limit{k}"), pivot.limits[k], limits[k]);
            }
            assert_eq!(pivot.extrapolate, c["use_motion_extrapolate"].as_bool().unwrap(), "{name} extrapolate");
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires ARP_POSE_CAPTURE from arp_pose_dependencies.py and its matching model"]
fn arp_ik_vertex_replay() -> anyhow::Result<()> {
    replay_character(false, false)
}

#[test]
#[ignore = "requires ARP_POSE_CAPTURE and ARP_HINGE_STAGES from arp_snap_reference.py"]
fn arp_hinge_plane_diagnostic() -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    let read = |key| -> anyhow::Result<serde_json::Value> {
        let path = std::env::var(key)?;
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    };
    let native = read("ARP_HINGE_STAGES")?;
    let rest = read("ARP_POSE_CAPTURE")?;
    ensure!(native["source"].is_string() && native["source"] == rest["source_sha256"]);
    let scale = rest["world"][0][0].as_f64().context("armature scale")? as f32;
    let point = |v: &serde_json::Value| -> anyhow::Result<Vec3> {
        Ok(Vec3::from_array(serde_json::from_value(v.clone())?))
    };
    let head = |name: &str| -> anyhow::Result<Vec3> {
        let m: [[f32; 4]; 4] = serde_json::from_value(rest["bones"][name]["rest"].clone())?;
        Ok(Vec3::new(m[0][3], m[1][3], m[2][3]))
    };
    let mut count = 0;
    for case in native["cases"].as_array().context("cases")? {
        let id = case["id"].as_str().context("id")?;
        let Some(side) = id.strip_prefix("foot_") else { continue };
        let upper = format!("thigh_ik_nostr.{side}");
        let lower = format!("leg_ik_nostr.{side}");
        let foot = format!("foot_ik_target.{side}");
        let lower_tip = head(&format!("foot_ref.{side}"))?;
        let a = head(&upper)?;
        let b = head(&lower)?;
        let stages = &case["pole_steps"][0]["stages"];
        let start = point(&stages[&upper]["head"])?;
        let goal = point(&stages[&foot]["head"])?;
        let middle = point(&stages[&lower]["head"])? - start;
        let tip = point(&stages[&lower]["tail"])? - start;
        let axis = (goal - start).normalize();
        let length = goal.distance(start);
        let bend = (middle - axis * middle.dot(axis)).normalize();
        let native_points = [middle, tip].map(|v| glam::Vec2::new(v.dot(axis), v.dot(bend)));
        let solved = arp_ik::solve_plane(b - a, lower_tip - b, length).context("IK plane")?;
        let error = |i: usize| (glam::Vec2::from(solved[i]) - native_points[i]).length() * scale * 1000.0;
        eprintln!("{id}-{} distance={length} native={native_points:?} studio={solved:?} knee_mm={} tip_mm={} len_error_mm={}",
            case["step"], error(0), error(1), ((tip - middle).length() - (lower_tip - b).length()).abs() * scale * 1000.0);
        if let Some(input) = case["pole_steps"][0].get("nostr_input") {
            let before = &input["unsolved"];
            let start = point(&before[&upper]["head"])?;
            let split = point(&before[&lower]["head"])?;
            let tip = point(&before[&lower]["tail"])?;
            let goal = point(&input["target"])?;
            let upper_input = split - start;
            let lower_input = tip - split;
            let normal = upper_input.cross(lower_input).normalize();
            let initial_length = goal.distance(start);
            let measured = arp_ik::solve_plane(upper_input, lower_input, initial_length)
                .context("measured IK plane")?;
            let mm = scale * 1000.0;
            let length_deltas = [
                upper_input.length() - (b - a).length(),
                lower_input.length() - (lower_tip - b).length(),
            ]
            .map(|v| v * mm);
            eprintln!(
                "{id}-{} measured knee_mm={} tip_mm={} target_out_of_plane_mm={} length_deltas_mm={:?}",
                case["step"],
                (glam::Vec2::from(measured[0]) - native_points[0]).length() * mm,
                (glam::Vec2::from(measured[1]) - native_points[1]).length() * mm,
                (goal - start).dot(normal) * mm,
                length_deltas,
            );
        }
        count += 1;
    }
    ensure!(count == 14);
    Ok(())
}

#[path = "arp_coverage.rs"]
mod arp_coverage;
#[path = "arp_independent.rs"]
mod arp_independent;

#[test]
#[ignore = "requires complete ARP_POSE_CAPTURE and matching isolated model"]
fn arp_full_body_replay() -> anyhow::Result<()> {
    replay_character(false, true)
}

#[test]
#[ignore = "diagnostic only: isolate rest-axis differences using ARP_POSE_CAPTURE"]
fn arp_reference_axes_replay() -> anyhow::Result<()> {
    anyhow::ensure!(std::env::var_os("ARP_VOLUME_DIR").is_none(), "do not overwrite Studio matrices");
    replay_character(true, false)
}

fn replay_character(reference_axes: bool, complete: bool) -> anyhow::Result<()> {
    use glam::Mat4;
    let path = crate::runtime::test_model_path()?;
    let mut loaded = crate::loader::load_glb(&path)?;
    let independent = complete.then(|| std::env::var_os("ARP_REPLAY_SHARP8")).flatten();
    let runtime = if independent.is_some() {
        let mut plan = crate::arp::attachments::Plan::suggested(&loaded.part_signature, &loaded.classifications);
        plan.selected.clear();
        plan.voxel_resolution = 8;
        crate::arp::runtime::attach_with_plan(&path, &mut loaded, Some(&plan))?
    } else {
        crate::arp::runtime::attach_runtime_rig(&path, &mut loaded)?
    };
    let capture_path = std::env::var("ARP_POSE_CAPTURE")?;
    let capture: serde_json::Value = serde_json::from_slice(&std::fs::read(&capture_path)?)?;
    if complete {
        arp_coverage::validate(&capture)?;
    }
    // Only rest bases and input channels belong here. The bundled translation
    // fixture has another character's limb lengths and control origins.
    let mut cases: serde_json::Value = serde_json::from_slice(include_bytes!(
        "../../../../../../../../assets/arp/ik_translation_fixture.json"
    ))?;
    for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
        let (limb, side) = id.split_once('_').unwrap();
        let key = format!("c_{limb}_ik.{side}");
        let basis = |name: &str| capture["bones"][name]["rest"].as_array().unwrap()[..3].to_vec();
        let inputs = capture["inputs"][&key].as_array().unwrap();
        assert_eq!(inputs.len(), if limb == "hand" { 11 } else { 10 });
        cases[id]["control"] = basis(&key).into();
        cases[id]["shoulder"] = basis(&format!("c_shoulder.{side}")).into();
        for channel in ["inputs", "rotations", "shoulders"] {
            cases[id][channel] = capture[channel][&key].clone();
        }
    }
    let scale = capture["world"][0][0].as_f64().unwrap() as f32;
    if capture["ik_grid"] == true {
        let world: [[f32; 4]; 4] = serde_json::from_value(capture["world"].clone())?;
        assert_eq!(Mat4::from_cols_array_2d(&world), Mat4::from_scale(Vec3::splat(scale)));
    }
    // 脚部支点由 Studio 按 ARP 原版公式从骨架生成，Blender 采样只用于对照。
    let dump: serde_json::Value = serde_json::from_slice(&std::fs::read(
        std::path::Path::new(&capture_path).with_file_name("dump.json"),
    )?)?;
    let mut markers = crate::arp::body_markers::BodyMarkers::new();
    for (name, value) in dump["auto_markers"].as_object().unwrap() {
        markers.insert(name.clone(), Vec3::from_array(serde_json::from_value(value.clone())?));
    }
    let foot_dir = [
        Vec3::from_array(serde_json::from_value(dump["foot_dir"]["left"].clone())?),
        Vec3::from_array(serde_json::from_value(dump["foot_dir"]["right"].clone())?),
    ];
    let options = crate::arp::body_source::default_options(true, scale);
    let arp_rig = crate::arp::pipeline::build_rig(&markers, foot_dir, &options).unwrap();
    let generated_rolls = [
        crate::arp::foot_roll::from_rig(&arp_rig, scale, "l").unwrap(),
        crate::arp::foot_roll::from_rig(&arp_rig, scale, "r").unwrap(),
    ];
    let matrix = |v: &serde_json::Value| {
        let mut rows: [[f32; 4]; 4] = serde_json::from_value(v.clone()).unwrap();
        for row in &mut rows[..3] { row[3] *= scale; }
        Mat4::from_cols_array_2d(&rows).transpose()
    };
    if reference_axes {
        for bone in &mut std::sync::Arc::make_mut(&mut loaded.skeleton).bones {
            let source = &capture["bones"][&bone.name];
            if source["deform"] == true {
                bone.axes = Mat3::from_mat4(matrix(&source["rest"]));
            }
        }
    }
    let mut bind = RigBind::build(&loaded.skeleton);
    bind.foot_rolls = runtime.foot_rolls;
    let bones: Vec<_> = capture["bones"].as_object().unwrap().iter()
        .filter(|(_, b)| b["deform"] == true)
        .map(|(name, b)| {
            let index = bind.bone_index(name).unwrap_or_else(|| panic!(
                "missing ARP deform bone {name}, check MODEL_BONES_STUDIO_WORKDIR and hand annotations"
            ));
            let rest = matrix(&b["rest"]);
            let offset = bind.bone_head(index).distance(rest.w_axis.truncate()) / scale;
            assert!(offset < 0.0001,
                "{name} rest offset {offset}, check MODEL_BONES_STUDIO_WORKDIR and ARP_POSE_CAPTURE");
            (index, name, rest.inverse())
        })
        .collect();
    assert_eq!(bones.len(), 68);
    if let Some(path) = std::env::var_os("ARP_SNAP_CAPTURE") {
        let data: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        assert_eq!(data["source"], capture["source_sha256"]);
        let frames = data["cases"].as_array().unwrap();
        assert_eq!(frames.len(), 24);
        let mut failed = 0;
        for (index, frame) in frames.iter().enumerate() {
            let id = ["hand_l", "hand_r", "foot_l", "foot_r"][index / 6];
            assert_eq!(frame["id"], id);
            assert_eq!(frame["step"], index % 6);
            let mut pose = PoseState::rest(bind.bone_count());
            let target = control_position(&cases[id], serde_json::from_value(frame["location"].clone())?) * scale;
            let turn = Mat3::from_rotation_z(frame["turn"].as_f64().unwrap() as f32);
            let end = bind.bone_index(controller_by_id(id).unwrap().bone).unwrap();
            assert!(pose.set_arp_stretch_influence(end,frame["stretch"].as_f64().unwrap() as f32,frame["auto"].as_f64().unwrap() as f32));
            assert!(pose.solve_arp_limb(&bind,id,target,turn,None));
            if id.starts_with("foot") {
                let v = |key: &str| Vec3::from_array(serde_json::from_value(frame[key].clone()).unwrap());
                assert!(pose.change_arp_foot_cursor(&bind,id,v("cursor")));
                assert!(pose.change_arp_toe_rotation(&bind,id,v("toe")));
            }
            assert!(pose.match_arp_fk(&bind,id));
            let mut peak = [0.0_f32; 3];
            for (j,v) in pose.arp_fk_angles(id).unwrap().iter().enumerate() {
                let expected: [[f32; 3]; 3] = serde_json::from_value(frame["rotations"][j].clone())?;
                // Blender drives the first FK control's uniform matrix_basis scale.
                let factor = if j == 0 { pose.arp_fk_length(id).unwrap() } else { 1.0 };
                let actual = Mat3::from_rotation_z(v.z)*Mat3::from_rotation_y(v.y)*Mat3::from_rotation_x(v.x) * factor;
                let diff = actual - Mat3::from_cols_array_2d(&expected).transpose();
                peak[0] = diff.to_cols_array().into_iter().map(f32::abs).fold(peak[0], f32::max);
            }
            let joints = compute_joint_matrices(&bind,&pose);
            for &(i,name,inverse) in &bones {
                let diff = joints[i] * inverse.inverse() - matrix(&frame["bones"][name]);
                assert!(diff.is_finite());
                peak[1] = peak[1].max(diff.w_axis.length()/scale);
                peak[2] = Mat3::from_mat4(diff).to_cols_array().into_iter().map(f32::abs).fold(peak[2],f32::max);
            }
            let length_error = (pose.arp_fk_length(id).unwrap() - frame["length"].as_f64().unwrap() as f32).abs();
            eprintln!("snap {id} {} {peak:?} length {length_error}",index%6);
            failed += usize::from(peak[0]>=1e-3 || peak[1]>=1e-4 || peak[2]>=1e-3 || length_error>=1e-4);
        }
        assert_eq!(failed,0);
    }
    if let Some(path) = std::env::var_os("ARP_STRETCH_CAPTURE") {
        let data: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        assert_eq!(data["source"], capture["source_sha256"]);
        assert_eq!(data["scale"].as_f64().unwrap() as f32, scale);
        let mut mismatches = Vec::new();
        for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
            let def = controller_by_id(id).unwrap();
            let chain = def.ik_chain.unwrap();
            let mut pose = PoseState::rest(bind.bone_count());
            let frames = data["cases"][id].as_array().unwrap();
            assert_eq!(frames.len(), 11);
            let target = control_position(&cases[id], [0.03, 0.07, -0.04]) * scale;
            assert!(pose.solve_arp_limb(&bind, id, target, Mat3::IDENTITY, None));
            for (step, frame) in frames.iter().enumerate() {
                let length = frame["length"].as_f64().unwrap() as f32;
                let influence = frame["influence"].as_f64().unwrap() as f32;
                pose.change_arp_stretch(&bind, chain, length, influence);
                if let Some(angle) = frame["twist"].as_f64() {
                    pose.change_arp_ik_twist(&bind, id, angle as f32);
                    assert_eq!(pose.arp_ik_twist(id), Some(angle as f32));
                    assert_eq!(pose.arp_stretch(bind.bone_index(chain[2]).unwrap()), Some((length, influence)));
                }
                let joints = compute_joint_matrices(&bind, &pose);
                let expected = Vec3::from_array(serde_json::from_value(frame["target"].clone())?);
                let handle = pose.control_anchor(&bind, &joints, def).unwrap();
                assert!((handle / scale).distance(expected) < 1e-4, "{id} step {step}");
                let mut peak = [0.0_f32; 2];
                for &(i, name, inverse) in &bones {
                    let got = joints[i] * inverse.inverse();
                    let reference = matrix(&frame["bones"][name]);
                    assert!(got.is_finite() && reference.is_finite());
                    peak[0] = peak[0].max(got.w_axis.distance(reference.w_axis) / scale);
                    let delta = Mat3::from_mat4(got - reference);
                    peak[1] = delta.to_cols_array().into_iter().map(f32::abs).fold(peak[1], f32::max);
                }
                if peak[0] >= 1e-4 || peak[1] >= 1e-3 {
                    mismatches.push((id, step, length, influence, peak));
                }
            }
        }
        eprintln!("ARP stretch: 44 frames x 68 bones, mismatches {mismatches:?}");
        assert!(mismatches.is_empty());
    }
    let vertices: Vec<_> = loaded.parts.iter().filter(|part| part.is_body)
        .flat_map(|p| &loaded.vertices[p.vertex_start..p.vertex_start + p.vertex_count]).collect();
    assert!(!vertices.is_empty());
    let samples: Vec<_> = vertices.iter().enumerate().map(|(body, vertex)| {
        let p = crate::face_bones::glb_point_to_sha(Vec3::from_array(vertex.position));
        let row = loaded.full_skin.get(&body).cloned().unwrap_or_else(|| {
            vertex.joints.iter().zip(&vertex.weights)
                .filter_map(|(&j, &w)| (w > 0.).then_some((j as usize, w))).collect()
        });
        (p, row)
    }).collect();
    eprintln!("{} body vertices, {} extended rows", samples.len(), loaded.full_skin.len());
    let mut audit = independent.map(|p| arp_independent::Audit::load(p, &bind, &samples, scale, capture["ik_grid"] == true)).transpose()?;
    let mut check = |label: &str, a: &[Mat4], b: &[Mat4]| {
        if let Some(test) = &mut audit { test.frame(label, &samples, a, b); }
    };
    let mut failures = Vec::new();
    for group in ["sequence_cases", "switch_cases", "thumb_cases", "twist_cases", "finger_cases"] {
        if capture.get(group).is_some() {
            if let Err(error) = super::arp_finger::replay(&bind, &bones, &samples, &capture, group, scale, matrix, &mut check) {
                failures.push(format!("{group}: {error}"));
            }
        }
    }
    if let Some(modes) = capture["mode_cases"].as_array() {
        assert_eq!(modes.len(), if capture["ik_grid"] == true { 64 } else { 16 });
        let mut pose = PoseState::rest(bind.bone_count());
        let mut worst = [0.0_f32; 3];
        for case in modes {
            let id = case["id"].as_str().unwrap();
            let label = case["label"].as_str().unwrap();
            let mode = case["mode"].as_str().unwrap();
            if mode == "fk" { pose.reset_all(); }
            let end = bind.bone_index(controller_by_id(id).unwrap().bone).unwrap();
            let length = case["length"].as_f64().unwrap_or(if mode == "length" { 1.12 } else { 1.0 });
            let influence = case["influence"].as_f64().unwrap_or(if mode == "auto" { 1.0 } else { 0.0 });
            assert!(pose.set_arp_stretch_influence(end, length as f32, influence as f32));
            let rotations: [[[f32; 3]; 3]; 3] = serde_json::from_value(case["rotations"].clone())?;
            let target = control_position(&cases[id], serde_json::from_value(case["location"].clone())?) * scale;
            if mode == "fk" {
                assert!(pose.solve_arp_limb(&bind, id, target, Mat3::IDENTITY, None));
                assert!(pose.switch_arp_fk(&bind, id, true));
                let angles = rotations.map(|m| {
                    let (z, y, x) = Mat3::from_cols_array_2d(&m).transpose().to_euler(glam::EulerRot::ZYX);
                    Vec3::new(x, y, z)
                });
                assert!(pose.change_arp_fk_angles(&bind, id, angles));
                assert_eq!(pose.arp_fk_angles(id), Some(angles));
            } else if mode == "ik_return" {
                let saved = pose.arp_fk_angles(id);
                assert!(pose.switch_arp_fk(&bind, id, false));
                assert_eq!(pose.arp_fk_angles(id), saved);
            } else {
                assert!(pose.solve_arp_limb(&bind, id, target, Mat3::IDENTITY, None));
            }
            assert_eq!(pose.arp_fk_active(id), mode == "fk");
            let actual = compute_joint_matrices(&bind, &pose);
            if mode != "fk" {
                let def = controller_by_id(id).unwrap();
                let handle = pose.control_anchor(&bind, &actual, def).unwrap();
                let control = label.split_once('/').unwrap().0;
                let expected = matrix(&capture["frames"][label][control]).w_axis.truncate();
                let error = handle.distance(expected) / scale;
                assert!(error < 0.0001, "{label} IK control error {error}");
            }
            let mut reference = vec![Mat4::IDENTITY; bind.bone_count()];
            for &(i, name, inverse) in &bones {
                let expected = matrix(&capture["frames"][label][name]);
                reference[i] = expected * inverse;
                let got = actual[i] * inverse.inverse();
                let pos = got.w_axis.distance(expected.w_axis) / scale;
                let rot = Mat3::from_mat4(got - expected).to_cols_array().into_iter().map(f32::abs).fold(0.0_f32, f32::max);
                assert!(got.is_finite());
                if (rot >= 0.001 || pos >= 0.0001) && !name.contains("finger") { eprintln!("{label} {name} pos {pos} rot {rot}"); }
                worst[0] = worst[0].max(pos);
                worst[1] = worst[1].max(rot);
            }
            check(label, &actual, &reference);
            arp_coverage::vertex_peak(&samples, &actual, &reference, scale, label, &mut worst[2]);
        }
        eprintln!("mode position/axis/vertex {worst:?}");
        if !(worst[0] < 0.0001 && worst[1] < 0.001 && worst[2] < 0.0001) {
            failures.push(format!("mode position/axis/vertex {worst:?}"));
        }
    }
    if let Some(body) = capture["body_cases"].as_array() {
        let mut labels: Vec<_> = body.iter().map(|c| c["label"].as_str().unwrap()).collect();
        labels.sort_unstable();
        let extended = labels.len() == 6;
        if extended {
            assert_eq!(labels, ["chest", "combined", "spine_01", "spine_02", "squat", "turn"]);
        } else {
            assert_eq!(labels, ["chest", "combined", "squat", "turn"]);
        }
        let upper = capture["upper_cases"].as_array();
        if let Some(cases) = upper {
            assert_eq!(cases.len(), 12);
        }
        let mut worst = [0.0_f32; 3];
        let mut foot_worst = [0.0_f32; 3];
        let feet = capture["foot_cases"].as_array();
        if let Some(cases) = feet { assert!([6, 10].contains(&cases.len())); }
        let combos = capture["foot_combos"].as_array();
        if let Some(items) = combos { assert_eq!(items.len(), 8); }
        let mut combo_worst = [0.0_f32; 3];
        for case in body.iter().chain(upper.into_iter().flatten()).chain(feet.into_iter().flatten())
            .chain(combos.into_iter().flatten()) {
            let label = case["label"].as_str().unwrap();
            let frame = &capture["frames"][label];
            let input = |key: &str| if case["inputs"].is_array() || case["control"].is_string() { 0.0 } else { case[key].as_f64().unwrap() as f32 };
            let mut pose = PoseState::rest(bind.bone_count());
            let combo = case["cursor"].is_array();
            let worst = if combo { &mut combo_worst } else if case["control"].is_string() { &mut foot_worst } else { &mut worst };
            let check_stages = |side: &str, stages: [Mat4; 4]| {
                let ik = format!("c_foot_ik.{side}");
                let parent = matrix(&frame[&ik]) * matrix(&capture["bones"][&ik]["rest"]).inverse();
                for (stem, stage) in ["foot_bank_01", "foot_bank_02", "foot_heel", "toes_end"].into_iter().zip(stages) {
                    let name = format!("{stem}.{side}");
                    let diff = parent * stage * matrix(&capture["bones"][&name]["rest"]) - matrix(&frame[&name]);
                    assert!(diff.to_cols_array().iter().all(|v| v.abs() < 0.0001), "{label} {name} {diff:?}");
                }
            };
            if let Some(control) = case["control"].as_str() {
                let side = case["side"].as_str().unwrap();
                let rig = generated_rolls[if side == "l" { 0 } else { 1 }];
                let axis = case["axis"].as_u64().unwrap() as usize;
                let amount = case["angle"].as_f64().unwrap() as f32;
                let mut cursor = Vec3::ZERO;
                let mut toe = Vec3::ZERO;
                if control == format!("c_foot_roll_cursor.{side}") { cursor[axis] = amount; }
                else {
                    assert_eq!(control, format!("c_toes_ik.{side}"));
                    toe[axis] = amount;
                }
                check_stages(side, rig.stages(cursor).unwrap());
                let id = format!("foot_{side}");
                if cursor != Vec3::ZERO {
                    let chain = controller_by_id(&id).unwrap().ik_chain.unwrap();
                    let target = ik_end_position(&bind, &pose, chain).unwrap();
                    assert!(pose.change_arp_foot_cursor(&bind, &id, cursor));
                    assert_eq!(pose.arp_foot_cursor(&bind, &id), Some(cursor));
                    assert!(ik_end_position(&bind, &pose, chain).unwrap().distance(target) < 1e-5);
                    let mut moved = pose.clone();
                    let next = target + Vec3::new(0.01, -0.02, 0.03) * scale;
                    solve_two_bone_ik(&bind, &mut moved, chain, next, -Vec3::Y);
                    assert!(ik_end_position(&bind, &moved, chain).unwrap().distance(next) < 1e-5);
                    assert!(moved.change_arp_foot_cursor(&bind, &id, Vec3::ZERO));
                    assert!(ik_end_position(&bind, &moved, chain).unwrap().distance(next) < 1e-5);
                    moved.reset_all();
                    assert_eq!(moved.arp_foot_cursor(&bind, &id), Some(Vec3::ZERO));
                } else {
                    assert!(pose.change_arp_toe_rotation(&bind, &id, toe));
                    assert_eq!(pose.arp_toe_rotation(&bind, &id), Some(toe));
                }
            }
            if input("shift") != 0.0 || input("turn") != 0.0 {
                pose.apply_arp_cog(&bind, Vec3::Z * input("shift") * scale, Mat3::from_rotation_z(input("turn")));
            }
            if combo {
                let side = case["side"].as_str().unwrap();
                let rig = generated_rolls[usize::from(side == "r")];
                let cursor = Vec3::from_array(serde_json::from_value(case["cursor"].clone())?);
                let location = Vec3::from_array(serde_json::from_value(case["location"].clone())?);
                let id = format!("foot_{side}");
                check_stages(side, rig.stages(cursor).unwrap());
                let chain = controller_by_id(&id).unwrap().ik_chain.unwrap();
                let target = control_position(&cases[&id], location.to_array()) * scale;
                assert!(pose.solve_arp_limb(&bind, &id, target, Mat3::from_rotation_z(input("yaw")), None));
                assert!(pose.change_arp_foot_cursor(&bind, &id, cursor));
                assert!(pose.change_arp_toe_rotation(&bind, &id, Vec3::X * input("toe")));
                let actual = ik_end_position(&bind, &pose, chain).unwrap();
                let expected = matrix(&frame[format!("c_foot_ik.{side}")]).w_axis.truncate();
                assert!(actual.distance(expected) / scale < 1e-4, "{label}: {actual} vs {expected}");
                let mut switched = pose.clone();
                assert!(switched.switch_arp_fk(&bind, &id, true));
                let angles = [Vec3::Z * 0.23, Vec3::X * 0.48, Vec3::Y * -0.21];
                assert!(switched.change_arp_fk_angles(&bind, &id, angles));
                assert!(switched.switch_arp_fk(&bind, &id, false));
                assert_eq!(switched.arp_fk_angles(&id), Some(angles));
                assert_eq!(switched.arp_foot_cursor(&bind, &id), Some(cursor));
                assert_eq!(switched.arp_toe_rotation(&bind, &id), Some(Vec3::X * input("toe")));
                let before = compute_joint_matrices(&bind, &pose);
                let after = compute_joint_matrices(&bind, &switched);
                for (i, (a, b)) in before.iter().zip(after).enumerate() {
                    assert!(a.abs_diff_eq(b, 1e-4), "{label} roundtrip {}", bind.names[i]);
                }
            }
            for id in ["spine_01", "spine_02", "chest"] {
                if combo { break; }
                if !extended && id != "chest" { continue; }
                let angle = input(id);
                if angle == 0.0 { continue; }
                let before = pose.clone();
                let i = bind.bone_index(controller_by_id(id).unwrap().bone).unwrap();
                pose.set_axis_rotation(i, 0, angle.to_degrees());
                pose.update_arp_rotation(&bind, &before, i);
            }
            if let Some(inputs) = case["inputs"].as_array() {
                assert!(!inputs.is_empty());
                for input in inputs {
                    let (name, axis, radians): (String, usize, f32) = serde_json::from_value(input.clone())?;
                    let i = bind.bone_index(&name).unwrap();
                    let before = pose.clone();
                    pose.set_axis_rotation(i, axis, radians.to_degrees());
                    pose.update_arp_rotation(&bind, &before, i);
                }
                if label == "turn_lift" {
                    let target = Vec3::from_array(serde_json::from_value(case["target"].clone())?) * scale;
                    assert!(pose.solve_arp_limb(&bind, "hand_l", target, Mat3::IDENTITY, None));
                }
            }
            let actual = compute_joint_matrices(&bind, &pose);
            let mut reference = vec![Mat4::IDENTITY; bind.bone_count()];
            for &(i, name, inverse) in &bones {
                let expected = matrix(&frame[name]);
                reference[i] = expected * inverse;
                let pos = actual[i].transform_point3(bind.bone_head(i)).distance(expected.w_axis.truncate()) / scale;
                let rot = (bind.world_rotation(i, &pose) - Mat3::from_mat4(expected)).to_cols_array().into_iter().map(f32::abs).fold(0.0_f32, f32::max);
                assert!(actual[i].is_finite() && pos.is_finite() && rot.is_finite());
                if rot >= 0.001 || pos >= 0.0001 { eprintln!("{label} {name} pos {pos} rot {rot}"); }
                worst[0] = worst[0].max(pos);
                worst[1] = worst[1].max(rot);
            }
            check(label, &actual, &reference);
            arp_coverage::vertex_peak(&samples, &actual, &reference, scale, label, &mut worst[2]);
        }
        if combos.is_some() {
            eprintln!("8 combo position/axis/vertex {combo_worst:?}");
            assert!(combo_worst[0] < 0.0001 && combo_worst[1] < 0.001 && combo_worst[2] < 0.0001);
        }
        if let Some(cases) = feet {
            eprintln!("{} foot position/axis/vertex {foot_worst:?}", cases.len());
            assert!(foot_worst[0] < 0.0001 && foot_worst[1] < 0.001 && foot_worst[2] < 0.0001);
        }
        eprintln!("body position/axis/vertex {worst:?}");
        assert!(worst[0] < 0.0001 && worst[1] < 0.001 && worst[2] < 0.0001);
    }
    for id in ["hand_l", "hand_r", "foot_l", "foot_r"] {
        let chain = controller_by_id(id).unwrap().ik_chain.unwrap();
        let (limb, side) = id.split_once('_').unwrap();
        let mut worst = 0.0_f32;
        let mut sum = 0.0_f64;
        let frame_count = cases[id]["inputs"].as_array().unwrap().len();
        for step in 0..frame_count {
            let frame = &capture["frames"][format!("c_{limb}_ik.{side}/{step}")];
            let mut reference = vec![Mat4::IDENTITY; bind.bone_count()];
            for &(i, name, inverse) in &bones {
                reference[i] = matrix(&frame[name]) * inverse;
            }
            let mut pose = PoseState::rest(bind.bone_count());
            drive_arp_frame(&bind, &mut pose, &cases[id], step, scale, chain);
            let actual = compute_joint_matrices(&bind, &pose);
            if complete {
                for &(i, name, inverse) in &bones {
                    let expected = matrix(&frame[name]);
                    let got = actual[i] * inverse.inverse();
                    let pos = got.w_axis.distance(expected.w_axis) / scale;
                    let axis = Mat3::from_mat4(got - expected).to_cols_array()
                        .into_iter().map(f32::abs).fold(0.0_f32, f32::max);
                    if !got.is_finite() || !expected.is_finite() || pos >= 0.0001 || axis >= 0.001 {
                        failures.push(format!("{id}/{step} {name}: position {pos} axis {axis}"));
                    }
                }
            }
            check(&format!("c_{limb}_ik.{side}/{step}"), &actual, &reference);
            if std::env::var("ARP_TRACE_FRAME").as_deref() == Ok(format!("{id}/{step}").as_str()) {
                for &(i, name, inverse) in &bones {
                    let diff = (actual[i] - reference[i]) * inverse.inverse();
                    eprintln!("{name} mm {:?} rotation {}", diff.w_axis.truncate() * (1000. / scale), Mat3::from_mat4(diff).to_cols_array().into_iter().map(f32::abs).fold(0.0, f32::max));
                }
            }
            let mut peak = (0.0_f32, 0);
            for (vertex, (p, row)) in samples.iter().enumerate() {
                let mut delta = Vec3::ZERO;
                for &(j, w) in row {
                    delta += (actual[j].transform_point3(*p) - reference[j].transform_point3(*p)) * w;
                }
                let error = delta.length() / scale;
                assert!(error.is_finite());
                sum += f64::from(error).powi(2);
                if error > peak.0 { peak = (error, vertex); }
            }
            if peak.0 > worst {
                worst = peak.0;
                eprintln!("{id}/{step} peak vertex {} error {} m", peak.1, worst);
            }
            if peak.0 >= 0.0001 {
                failures.push(format!("{id}/{step} vertex {} maximum {} m", peak.1, peak.0));
            }
        }
        let count = vertices.len() * frame_count;
        eprintln!("{id} {count} samples max {worst} rms {}", (sum / count as f64).sqrt());
    }
    anyhow::ensure!(failures.is_empty(), "{}", failures.join("\n"));
    if let Some(test) = audit { test.finish(&capture); }
    Ok(())
}

#[test]
fn layout_projects_body_and_face_sets() {
    let bind = bind_of(vec![
        bone("root.x", None, Vec3::new(0.0, 0.0, -0.49)),
        bone("spine_01.x", Some("root.x"), Vec3::new(0.0, 0.0, 0.1)),
        bone("spine_02.x", Some("spine_01.x"), Vec3::new(0.0, 0.0, 0.2)),
        bone("spine_03.x", Some("spine_02.x"), Vec3::new(0.0, 0.0, 0.3)),
        bone("head.x", Some("spine_03.x"), Vec3::new(0.0, -0.02, 0.5)),
        bone("arm_stretch.l", Some("spine_03.x"), Vec3::new(0.15, 0.0, 0.45)),
        bone("forearm_stretch.l", Some("arm_stretch.l"), Vec3::new(0.25, 0.0, 0.45)),
        bone("hand.l", Some("forearm_stretch.l"), Vec3::new(0.4, 0.0, 0.45)),
        bone("arm_stretch.r", Some("spine_03.x"), Vec3::new(-0.15, 0.0, 0.45)),
        bone(
            "forearm_stretch.r",
            Some("arm_stretch.r"),
            Vec3::new(-0.25, 0.0, 0.45),
        ),
        bone("hand.r", Some("forearm_stretch.r"), Vec3::new(-0.4, 0.0, 0.45)),
        bone("thigh_stretch.l", Some("spine_01.x"), Vec3::new(0.08, 0.0, 0.05)),
        bone("leg_stretch.l", Some("thigh_stretch.l"), Vec3::new(0.08, 0.0, -0.2)),
        bone("foot.l", Some("leg_stretch.l"), Vec3::new(0.08, -0.01, -0.45)),
        bone("thigh_stretch.r", Some("spine_01.x"), Vec3::new(-0.08, 0.0, 0.05)),
        bone("leg_stretch.r", Some("thigh_stretch.r"), Vec3::new(-0.08, 0.0, -0.2)),
        bone("foot.r", Some("leg_stretch.r"), Vec3::new(-0.08, -0.01, -0.45)),
        bone("jaw", None, Vec3::new(0.0, -0.05, 0.55)),
        bone("eye_l", None, Vec3::new(0.03, -0.06, 0.6)),
        bone("eye_r", None, Vec3::new(-0.03, -0.06, 0.6)),
        bone("lid_upper_l", None, Vec3::new(0.03, -0.065, 0.62)),
        bone("lid_upper_r", None, Vec3::new(-0.03, -0.065, 0.62)),
        bone("brow_l", None, Vec3::new(0.03, -0.06, 0.66)),
        bone("brow_r", None, Vec3::new(-0.03, -0.06, 0.66)),
    ]);
    let pose = PoseState::rest(bind.bone_count());
    let values = ControllerValues::default();
    let body = layout_controllers(
        &bind,
        &pose,
        Mat4::IDENTITY,
        1.0,
        ControllerGroup::Body,
        &values,
    );
    assert_eq!(
        body.len(),
        10,
        "body layouts: {:?}",
        body.iter().map(|layout| layout.id).collect::<Vec<_>>()
    );
    let face = layout_controllers(
        &bind,
        &pose,
        Mat4::IDENTITY,
        1.0,
        ControllerGroup::Face,
        &values,
    );
    assert_eq!(
        face.len(),
        7,
        "face layouts: {:?}",
        face.iter().map(|layout| layout.id).collect::<Vec<_>>()
    );
    for item in &face {
        let radius = match item.form {
            ControllerForm::Gaze { radius, .. } | ControllerForm::Arc { radius, .. } => radius,
            other => panic!("face controller must be an arc or gaze: {other:?}"),
        };
        assert!(radius > 5.0, "{} radius {radius}", item.id);
    }
}

fn finger_bone(name: &str, parent: Option<&str>, head: Vec3, tail: Vec3) -> SkeletonBone {
    SkeletonBone {
        name: name.to_string(),
        parent: parent.map(str::to_string),
        head,
        tail,
        deform: true,
        axes: Mat3::IDENTITY,
    }
}

#[test]
fn finger_controllers_write_probe_mapping_and_reset() {
    let bind = bind_of(vec![
        finger_bone(
            "thumb1.l",
            None,
            Vec3::new(0.10, 0.02, 0.20),
            Vec3::new(0.14, 0.0, 0.17),
        ),
        finger_bone(
            "c_thumb2.l",
            Some("thumb1.l"),
            Vec3::new(0.14, 0.0, 0.17),
            Vec3::new(0.17, -0.03, 0.13),
        ),
        finger_bone(
            "c_thumb3.l",
            Some("c_thumb2.l"),
            Vec3::new(0.17, -0.03, 0.13),
            Vec3::new(0.20, -0.05, 0.10),
        ),
        finger_bone(
            "index1.l",
            None,
            Vec3::new(0.10, 0.01, 0.20),
            Vec3::new(0.17, 0.01, 0.20),
        ),
        finger_bone(
            "c_index2.l",
            Some("index1.l"),
            Vec3::new(0.17, 0.01, 0.20),
            Vec3::new(0.21, 0.01, 0.20),
        ),
        finger_bone(
            "c_index3.l",
            Some("c_index2.l"),
            Vec3::new(0.21, 0.01, 0.20),
            Vec3::new(0.25, 0.01, 0.20),
        ),
        finger_bone(
            "pinky1.l",
            None,
            Vec3::new(0.10, 0.10, 0.20),
            Vec3::new(0.16, 0.11, 0.20),
        ),
        finger_bone(
            "c_pinky2.l",
            Some("pinky1.l"),
            Vec3::new(0.16, 0.11, 0.20),
            Vec3::new(0.20, 0.11, 0.20),
        ),
        finger_bone(
            "c_pinky3.l",
            Some("c_pinky2.l"),
            Vec3::new(0.20, 0.11, 0.20),
            Vec3::new(0.23, 0.11, 0.20),
        ),
    ]);
    let mut pose = PoseState::rest(bind.bone_count());
    let idx = |name: &str| bind.bone_index(name).expect("bone");
    let mut values = ControllerValues::default();
    values.finger_curl[0][1] = 1.0;
    apply_finger_controllers(&bind, &mut pose, &values);
    assert_eq!(pose.axis_degrees(idx("index1.l")), [55.0, 0.0, 0.0]);
    assert_eq!(pose.axis_degrees(idx("c_index2.l")), [65.0, 0.0, 0.0]);
    assert_eq!(pose.axis_degrees(idx("c_index3.l")), [50.0, 0.0, 0.0]);

    // Thumb opposition at 1 reproduces the probe angles (abduct 40 on X,
    // swing +/-55 on Z; 10 deg flex on the two phalanges).
    let mut values = ControllerValues::default();
    values.thumb_opposition[0] = 1.0;
    apply_finger_controllers(&bind, &mut pose, &values);
    let thumb_01 = pose.axis_degrees(idx("thumb1.l"));
    assert_eq!(thumb_01[0], 40.0);
    assert_eq!(thumb_01[1], 0.0);
    assert_eq!(thumb_01[2].abs(), 55.0);
    assert_eq!(pose.axis_degrees(idx("c_thumb2.l")), [10.0, 0.0, 0.0]);
    assert_eq!(pose.axis_degrees(idx("c_thumb3.l")), [10.0, 0.0, 0.0]);

    // Thumb curl and opposition add on the hinge axis.
    let mut values = ControllerValues::default();
    values.finger_curl[0][0] = 1.0;
    values.thumb_opposition[0] = 1.0;
    apply_finger_controllers(&bind, &mut pose, &values);
    assert_eq!(pose.axis_degrees(idx("thumb1.l"))[0], 55.0);
    assert_eq!(pose.axis_degrees(idx("c_thumb2.l")), [40.0, 0.0, 0.0]);
    assert_eq!(pose.axis_degrees(idx("c_thumb3.l")), [45.0, 0.0, 0.0]);

    apply_finger_controllers(&bind, &mut pose, &ControllerValues::default());
    for name in [
        "thumb1.l",
        "c_thumb2.l",
        "c_thumb3.l",
        "index1.l",
        "c_index2.l",
        "c_index3.l",
    ] {
        let angles = pose.axis_degrees(idx(name));
        assert!(
            angles.iter().all(|value| value.abs() < 1e-4),
            "{name}: {angles:?}"
        );
    }
}

#[test]
fn hand_layout_hit_test_and_focus() {
    let bind = bind_of(vec![
        finger_bone(
            "hand.l",
            None,
            Vec3::new(0.10, 0.05, 0.10),
            Vec3::new(0.17, 0.04, 0.10),
        ),
        finger_bone(
            "thumb1.l",
            Some("hand.l"),
            Vec3::new(0.12, 0.02, 0.12),
            Vec3::new(0.16, 0.0, 0.10),
        ),
        finger_bone(
            "c_thumb2.l",
            Some("thumb1.l"),
            Vec3::new(0.16, 0.0, 0.10),
            Vec3::new(0.19, -0.02, 0.07),
        ),
        finger_bone(
            "c_thumb3.l",
            Some("c_thumb2.l"),
            Vec3::new(0.19, -0.02, 0.07),
            Vec3::new(0.21, -0.03, 0.05),
        ),
        finger_bone(
            "index1.l",
            Some("hand.l"),
            Vec3::new(0.13, 0.02, 0.10),
            Vec3::new(0.19, 0.02, 0.10),
        ),
        finger_bone(
            "c_index2.l",
            Some("index1.l"),
            Vec3::new(0.19, 0.02, 0.10),
            Vec3::new(0.23, 0.02, 0.10),
        ),
        finger_bone(
            "c_index3.l",
            Some("c_index2.l"),
            Vec3::new(0.23, 0.02, 0.10),
            Vec3::new(0.27, 0.02, 0.10),
        ),
        finger_bone(
            "head.x",
            None,
            Vec3::new(0.0, 0.0, 0.5),
            Vec3::new(0.0, 0.0, 0.7),
        ),
    ]);
    let pose = PoseState::rest(bind.bone_count());
    let values = ControllerValues::default();
    let layouts = layout_controllers(
        &bind,
        &pose,
        Mat4::IDENTITY,
        1.0,
        ControllerGroup::Hand,
        &values,
    );
    let ids: Vec<&str> = layouts.iter().map(|item| item.id).collect();
    assert!(ids.contains(&"index_l"), "hand layouts: {ids:?}");
    let index = layouts
        .iter()
        .find(|item| item.id == "index_l")
        .expect("index");
    let ControllerForm::Finger { points, .. } = index.form else {
        panic!("finger form")
    };
    let mid = [
        (points[2][0] + points[3][0]) * 0.5,
        (points[2][1] + points[3][1]) * 0.5,
    ];
    assert_eq!(hit_test_controllers(&layouts, mid, 1.0), Some("index_l"));
    assert_eq!(
        hit_test_controllers(&layouts, [mid[0], mid[1] + 80.0], 1.0),
        None
    );
    let length = finger_length_px(&bind, &pose, Mat4::IDENTITY, 1.0, "index1.l").expect("length");
    assert!(length > 50.0, "length {length}");
    let (group, _) = focus_controller_group(&bind, &pose, Mat4::IDENTITY, 1.0, 1.0);
    assert_eq!(group, ControllerGroup::Body);
    let (group, side) = focus_controller_group(&bind, &pose, Mat4::IDENTITY, 1.0, 3.0);
    assert_eq!(group, ControllerGroup::Hand);
    assert_eq!(side, Some(ControllerSide::Left));
}
