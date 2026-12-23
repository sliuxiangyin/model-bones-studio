use super::*;
use crate::skeleton::{RigStatus, SkeletonBone};
use glam::Mat3;

// Each active segment points up in the source. Moving the pelvis tail
// rotates and stretches just the pelvic contribution, not the whole body.
fn fixture() -> (Template, DraftSkeleton) {
    let mut joints: Vec<_> = (0..55).map(|i| [0., i as f32, 0.]).collect();
    joints[1][0] = 1.;
    joints[4][0] = 1.;
    let source = Template {
        format: "smplx-rest-v1".into(),
        vertices: vec![[0., 0., 0.], [1., 1., 0.], [0., 0., -1.]],
        faces: vec![[0, 1, 2]],
        joints,
        weights: [0, 1, 0]
            .map(|j| {
                let mut row = vec![0.; 55];
                row[j] = 1.;
                row
            })
            .to_vec(),
    };
    let bones = MAP[..23]
        .iter()
        .enumerate()
        .rev()
        .map(|(i, name)| {
            let head = sha(source.joints[i]) + Vec3::Y;
            SkeletonBone {
                name: name.as_str().into(),
                parent: None,
                head,
                tail: head + Vec3::Z * 3.,
                deform: true,
                axes: Mat3::IDENTITY,
            }
        })
        .collect();
    (
        source,
        DraftSkeleton {
            status: RigStatus::Draft,
            bones,
            character_height: 1.,
        },
    )
}

#[test]
fn fitted_triangle_interpolates_in_palette_order() {
    let (source, mut skeleton) = fixture();
    let mut control = skeleton.bones[0].clone();
    control.name = EyeL.as_str().into();
    control.deform = false;
    skeleton.bones.insert(0, control);
    let mesh = BodyMesh {
        positions: vec![Vec3::new(0.25, 1.25, 0.25), Vec3::Y],
        triangles: vec![],
    };
    let result = solve(&source, &mesh, &skeleton).unwrap();
    assert_eq!(result.palette.len(), 23);
    assert_eq!(result.palette[0], Jaw.as_str());
    let slots = result.per_vertex[0];
    assert_eq!(slots[0].bone, 22);
    assert!((slots[0].weight - 0.75).abs() < 1e-5);
    assert_eq!(slots[1].bone, 21);
    assert!((slots[1].weight - 0.25).abs() < 1e-5);
    for slot in &slots[2..] {
        assert_eq!((slot.bone, slot.weight), (0, 0.));
    }
    assert_eq!(result.per_vertex[1][0].weight, 1.);
    let distant = BodyMesh {
        positions: vec![Vec3::splat(10.)],
        triangles: vec![],
    };
    assert!(solve(&source, &distant, &skeleton).is_err());
}

#[test]
fn segment_fit_and_optional_joint_mapping() {
    let (source, mut skeleton) = fixture();
    let pelvis = skeleton.bones.last_mut().unwrap();
    pelvis.tail = pelvis.head + Vec3::X * 6.;
    let palette: Vec<_> = skeleton.bones.iter().map(|b| b.name.clone()).collect();
    let fitted = segments(&source, &skeleton, &palette).unwrap();
    assert!(
        fitted[0]
            .apply(Vec3::Z * 3.)
            .distance(Vec3::Y + Vec3::X * 6.)
            < 1e-5
    );
    assert_eq!(fitted[23].bone, fitted[15].bone);
    assert_eq!(fitted[22].bone, 0);
    assert_eq!(fitted[25].bone, fitted[20].bone);
    assert_eq!(fitted[54].bone, fitted[21].bone);
    assert_ne!(fitted[25].bone, fitted[54].bone);
    assert!(segments(&source, &skeleton, &palette[..22]).is_err());
}

#[test]
fn nearest_edge_across_tree_and_top_four() {
    let points: Vec<_> = (0..18)
        .flat_map(|i| {
            let p = Vec3::Z * i as f32;
            [p, p + Vec3::X, p + Vec3::Y]
        })
        .collect();
    let faces: Vec<_> = (0..18)
        .rev()
        .map(|i| [3 * i, 3 * i + 1, 3 * i + 2])
        .collect();
    let tree = surface::Surface::new(&points, &faces).unwrap();
    let (face, bary) = tree.nearest(Vec3::new(0.75, 0.75, 10.1), 2.).unwrap();
    assert_eq!(face, [30, 31, 32]);
    assert_eq!(bary, [0., 0.5, 0.5]);
    let slots = top_four(&[0.1, 0.2, 0.3, 0.25, 0.15]).unwrap();
    assert_eq!(slots.map(|s| s.bone), [2, 3, 1, 4]);
    assert!((slots.iter().map(|s| s.weight).sum::<f32>() - 1.).abs() < 1e-6);
}

#[test]
fn reject_invalid_template_rows_and_faces() {
    let (mut source, skeleton) = fixture();
    source.vertices.resize(10475, [0.; 3]);
    source.faces.resize(20908, [0, 1, 2]);
    source.weights.resize(10475, source.weights[0].clone());
    let json = serde_json::json!({
        "format":"smplx-rest-v1", "vertices":source.vertices, "faces":source.faces,
        "joints":source.joints, "weights":source.weights,
    });
    let mut source: Template = serde_json::from_slice(&serde_json::to_vec(&json).unwrap()).unwrap();
    source.validate().unwrap();
    let mesh = BodyMesh {
        positions: vec![Vec3::Y],
        triangles: vec![],
    };
    let result = solve(&source, &mesh, &skeleton).unwrap();
    assert_eq!(result.per_vertex[0][0].bone, 22);
    source.weights[1][0] = -1.;
    assert!(source.validate().is_err());
    source.weights[1][0] = 0.;
    source.faces[0][0] = 10475;
    assert!(source.validate().is_err());
}
