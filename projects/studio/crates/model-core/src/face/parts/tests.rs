use super::*;

fn part(node: &str, confirmed: bool) -> PartClassification {
    PartClassification {
        node: node.to_string(),
        primitive: 0,
        kind: PartKind::Cloth,
        bone: None,
        confidence: 0.6,
        confirmed,
        note: String::new(),
        manual: false,
    }
}

#[test]
fn eye_side_follows_assigned_bone_only_for_generic_eyes() {
    use crate::config::BoneName;
    let mut c = part("sphere", true);
    c.kind = PartKind::Eyeball;
    assert_eq!(c.resolved_kind(), PartKind::Eyeball);
    c.bone = Some(BoneName::EyeL.as_str().into());
    assert_eq!(c.resolved_kind(), PartKind::EyeLeft);
    c.bone = Some(BoneName::EyeR.as_str().into());
    assert_eq!(c.resolved_kind(), PartKind::EyeRight);
    c.kind = PartKind::EyeLeft;
    assert_eq!(c.resolved_kind(), PartKind::EyeLeft);
}

#[test]
fn geometric_lashes_require_eye_proximity_unless_manual() {
    use crate::config::BoneName;
    let eyes = [(BoneName::EyeL, 1.), (BoneName::EyeR, -1.)].map(|(bone, x)| LandmarkCandidate {
        id: bone.as_str(),
        position: Vec3::X * x,
        auto_position: Vec3::X * x,
        edited: false,
        confirmed: true,
        confidence: 1.,
    });
    for (height, manual, expected) in [
        (0., false, PartKind::Lash),
        (-8., false, PartKind::Unknown),
        (-8., true, PartKind::Lash),
    ] {
        let mut p = PartGeometry::from_scene_bounds("sheet".into(), 0, 2, -Vec3::ONE, Vec3::ONE);
        p.min.z += height;
        p.max.z += height;
        let mut c = part("sheet", false);
        c.kind = PartKind::Lash;
        c.manual = manual;
        refine_bindings(&[p], std::slice::from_mut(&mut c), &eyes);
        assert_eq!(c.kind, expected);
    }
}

#[test]
fn pending_parts_split_by_acceptance() {
    let parts = vec![
        part("衣服-主", false),
        part("新出现的部件", false),
        part("左-眼球", true),
    ];
    let report = check_pending(&parts);
    assert_eq!(report.accepted, vec!["衣服-主#0".to_string()]);
    assert_eq!(report.blocking, vec!["新出现的部件#0".to_string()]);
    assert!(!report.passed());
    let text = format_pending(&report, &parts);
    assert!(text.contains("1 blocking"));
    assert!(!text.contains("will not follow"));
}

#[test]
fn fully_confirmed_classification_passes() {
    let report = check_pending(&[part("左-眼球", true)]);
    assert!(report.passed());
    assert_eq!(report.total(), 0);
}

use crate::{
    landmarks::LandmarkCandidate,
    loader::{MeshPart, Vertex},
    skeleton::{RigStatus, SkeletonBone},
};
use bytemuck::Zeroable;

fn mesh(start: usize) -> MeshPart {
    MeshPart {
        source_node: 0,
        is_body: false,
        node: "HG_Eyes".into(),
        primitive: 0,
        index_start: start,
        index_count: 3,
        vertex_start: start,
        vertex_count: 3,
        min: Vec3::new(-1.2, -0.2, -0.2),
        max: Vec3::new(1.2, 0.2, 0.2),
    }
}

fn eye_skeleton() -> DraftSkeleton {
    let bones = [("head", 0.), ("eye_l", 1.), ("eye_r", -1.)]
        .into_iter()
        .map(|(name, x)| SkeletonBone {
            name: name.to_owned(),
            parent: None,
            head: Vec3::X * x,
            tail: Vec3::Y,
            deform: false,
            axes: glam::Mat3::IDENTITY,
        })
        .collect();
    DraftSkeleton {
        status: RigStatus::Draft,
        bones,
        character_height: 10.,
    }
}

#[test]
fn shared_eyes_partition_once_and_respect_single_side() {
    let p = mesh(0);
    let geom = PartGeometry::from_scene_bounds(p.node.clone(), 0, 1, p.min, p.max);
    let mut entry = part(&p.node, false);
    entry.kind = PartKind::Eyeball;
    let classes = &mut [entry];
    let eyes = [("eye_l", 1.), ("eye_r", -1.)].map(|(id, x)| LandmarkCandidate {
        id,
        position: Vec3::X * x,
        auto_position: Vec3::X * x,
        edited: false,
        confirmed: true,
        confidence: 1.,
    });
    let geometry = [geom];
    refine_bindings(&geometry, classes, &eyes[..1]);
    assert!(!classes[0].confirmed);
    refine_bindings(&geometry, classes, &eyes);
    assert!(classes[0].confirmed);
    let skeleton = eye_skeleton();
    let meshes = [p];
    for (kind, expected) in [
        (PartKind::Eyeball, [1, 2, 1]),
        (PartKind::EyeRight, [0, 2, 0]),
        (PartKind::EyeLeft, [1, 0, 1]),
    ] {
        classes[0].kind = kind;
        assert_eq!(PartKind::from_label(kind.label()), Some(kind));
        assign_bones(classes, &geometry, &skeleton);
        assert!(classes[0].bone.is_none());
        let mut vertices = [1., -1., 0.8].map(|x| Vertex {
            position: [x, 0., 0.],
            ..Vertex::zeroed()
        });
        bind_shared_eyes(&meshes, classes, &mut vertices, &skeleton);
        assert_eq!(vertices.map(|v| v.joints[0]), expected);
    }
}

#[test]
fn body_selection_preserves_scene_indices_excludes_clothes_and_handles_missing_tongue() {
    let mut parts = [mesh(0), mesh(3), mesh(6)];
    let mut classes = [part("body", true), part("衣服", true), part("body2", true)];
    classes[0].kind = PartKind::Body;
    classes[2].kind = PartKind::Body;
    let mut points = vec![];
    let mut triangles = vec![];
    let mut ranges = vec![];
    let vertices = [Vertex::zeroed(); 9];
    apply_body_selection(
        &mut parts,
        &classes,
        &vertices,
        &[0, 1, 2, 3, 4, 5, 6, 7, 8],
        &mut points,
        &mut triangles,
        &mut ranges,
    )
    .unwrap();
    assert_eq!(triangles, [[0, 1, 2], [3, 4, 5]]);
    assert_eq!(ranges, [(0, 3, 0), (6, 3, 3)]);
    assert!(!parts[1].is_body);
}

#[test]
fn teeth_need_two_separate_rows_and_follow_head_and_jaw() {
    let tooth = |z| PartGeometry {
        node: "Teeth".into(),
        primitive: 0,
        triangles: 12,
        min: Vec3::Z * z,
        max: Vec3::Z * (z + 0.1),
    };
    let mut kinds = [Some(PartKind::Teeth); 2];
    resolve_teeth(&mut kinds[..1], &[tooth(0.)]);
    resolve_teeth(&mut kinds, &[tooth(0.), tooth(0.)]);
    assert_eq!(kinds, [Some(PartKind::Teeth); 2]);
    resolve_teeth(&mut kinds, &[tooth(0.), tooth(0.3)]);
    assert_eq!(
        kinds,
        [Some(PartKind::TeethLower), Some(PartKind::TeethUpper)]
    );
    let mut skeleton = eye_skeleton();
    skeleton.bones[1].name = "jaw".into();
    assert_eq!(
        target_bone(PartKind::TeethLower, false, &skeleton).as_deref(),
        Some("jaw")
    );
    assert_eq!(
        target_bone(PartKind::TeethUpper, false, &skeleton).as_deref(),
        Some("head")
    );
}

#[test]
fn named_dental_arch_needs_unique_consistent_assignment() {
    let anchors = [
        ("eye_l", Vec3::X),
        ("eye_r", -Vec3::X),
        ("jaw", -Vec3::Z * 2.),
    ]
    .map(|(id, position)| LandmarkCandidate {
        id,
        position,
        auto_position: position,
        confidence: 1.,
        confirmed: true,
        edited: false,
    });
    let row = |name: &str, z: f32| PartGeometry {
        node: name.into(),
        primitive: 0,
        triangles: 10,
        min: Vec3::new(-0.6, -0.5, z - 0.8),
        max: Vec3::new(0.6, 0.5, z + 0.8),
    };
    let mut parts = [row("HG_TeethUpper", -1.), row("HG_TeethLower", -1.6)];
    let mut classes = parts.each_ref().map(|p| {
        let mut c = part(&p.node, false);
        c.kind = name_prior(&p.node).unwrap();
        c
    });
    refine_bindings(&parts, &mut classes, &anchors);
    assert!(classes.iter().all(|c| c.confirmed));
    parts.swap(0, 1);
    refine_bindings(&parts, &mut classes, &anchors);
    assert!(classes.iter().all(|c| !c.confirmed));
    classes[1].kind = PartKind::TeethUpper;
    classes[0].manual = true;
    classes[0].confirmed = true;
    refine_bindings(&parts, &mut classes, &anchors);
    assert!(classes[0].confirmed && !classes[1].confirmed);
}
