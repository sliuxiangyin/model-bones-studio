use super::*;
use crate::skeleton::{DraftSkeleton, RigStatus, SkeletonBone};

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
    assert_eq!(ids.len(), 27);
    assert_eq!(controllers_in_group(ControllerGroup::Body).count(), 10);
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
