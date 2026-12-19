use super::{hand_fit::center_joints, weights::apply_hand_weight_rules};
use crate::{
    hand_bones::HandPoints,
    skeleton::{DraftSkeleton, RigStatus, SkeletonBone},
    skinning::{BodyMesh, Influence, SkinWeights},
};
use glam::{Mat3, Vec3};

// Two almost-touching fingers with separate distal surfaces and a connected
// web only at the base. The two inner walls are nearly equidistant from both
// axes. Also duplicate one vertex to model a split along a UV seam.
#[test]
fn near_contact_is_not_a_web() {
    for (side, scale, radius, steps) in [
        ("l", 0.01, 0.17, 8),
        ("r", 1.0, 0.24, 16),
        ("l", 100., 0.29, 12),
    ] {
        let mirror = if side == "l" { 1. } else { -1. };
        let point = |x, y, z| Vec3::new(z, x * mirror, y) * scale;
        let mut mesh = BodyMesh {
            positions: vec![],
            triangles: vec![],
        };
        let mut skeleton = DraftSkeleton {
            status: RigStatus::Draft,
            bones: vec![],
            character_height: 30. * scale,
        };
        let mut bone = |name: String, head, tail| {
            skeleton.bones.push(SkeletonBone {
                name,
                parent: None,
                head,
                tail,
                axes: Mat3::IDENTITY,
                deform: true,
            })
        };
        bone(
            format!("hand_{side}"),
            point(-1., 0., 0.),
            point(0., 0., 0.),
        );
        for (i, finger) in ["index", "middle"].iter().enumerate() {
            let y = i as f32 * 2.025 * radius;
            for j in 0..3 {
                bone(
                    format!("{finger}_0{}_{side}", j + 1),
                    point(j as f32, y, 0.),
                    point(j as f32 + 1., y, 0.),
                );
            }
            for k in 0..=12 {
                let start = mesh.positions.len() as u32;
                for a in 0..steps {
                    let angle = std::f32::consts::TAU * a as f32 / steps as f32;
                    mesh.positions.push(point(
                        k as f32 / 4.,
                        y + radius * angle.cos(),
                        radius * angle.sin(),
                    ));
                    if k > 0 {
                        let (u, v) = (start + a, start + (a + 1) % steps);
                        mesh.triangles
                            .extend([[u - steps, v - steps, u], [u, v - steps, v]]);
                    }
                }
            }
        }
        let other = 13 * steps + steps / 2;
        mesh.triangles
            .extend([[0, steps, other], [other, steps, other + steps]]);
        mesh.positions.push(mesh.positions[(11 * steps) as usize]);
        let mut hand = [Influence {
            bone: 0,
            weight: 0.,
        }; 4];
        hand[0].weight = 1.;
        let mut weights = SkinWeights {
            solver: String::new(),
            palette: skeleton.bones.iter().map(|b| b.name.clone()).collect(),
            per_vertex: vec![hand; mesh.positions.len()],
            jaw_region: None,
        };
        let counts = apply_hand_weight_rules(&mut weights, &mesh, &skeleton);
        assert_eq!(counts.0 + counts.1, mesh.positions.len());
        for (v, slot) in weights.per_vertex.iter().enumerate() {
            assert!((slot.iter().map(|inf| inf.weight).sum::<f32>() - 1.).abs() < 1e-5);
            assert!(slot.windows(2).all(|p| p[0].weight >= p[1].weight));
            if mesh.positions[v].y.abs() >= 1.1 * scale {
                let owner = if v < (13 * steps) as usize || v + 1 == mesh.positions.len() {
                    "index"
                } else {
                    "middle"
                };
                for inf in slot.iter().filter(|inf| inf.weight > 1e-5) {
                    assert!(
                        weights.palette[inf.bone as usize].starts_with(owner),
                        "{side} {v} {slot:?}"
                    );
                }
            }
        }
        assert_eq!(
            weights
                .per_vertex
                .last()
                .unwrap()
                .map(|i| (i.bone, i.weight)),
            weights.per_vertex[(11 * steps) as usize].map(|i| (i.bone, i.weight))
        );
        skeleton.bones.truncate(3);
        assert_eq!(
            apply_hand_weight_rules(&mut weights, &mesh, &skeleton),
            (0, 0)
        );
    }
}

#[test]
fn center_surface_landmarks_only_with_unambiguous_thickness() {
    for scale in [0.01, 1.0, 100.] {
        let p = |x, y, z| Vec3::new(z, y, x) * scale;
        let mut hand = HandPoints {
            points: [Vec3::ZERO; 21],
        };
        // The wrist, index and little finger landmarks are on the same skin plane.
        hand.points[0] = p(-1., 0., 0.25);
        hand.points[17] = p(0., 2., 0.25);
        hand.points[4] = p(0., -1., -1.);
        for j in 0..4 {
            hand.points[5 + j] = p(j as f32, 0., 0.25);
        }
        let mut mesh = BodyMesh {
            positions: vec![],
            triangles: vec![],
        };
        for (layer, z) in [0.25, -0.25, 0.5].into_iter().enumerate() {
            let base = mesh.positions.len() as u32;
            mesh.positions.extend([
                p(-0.5, -0.3, z),
                p(3.5, -0.3, z),
                p(3.5, 0.3, z),
                p(-0.5, 0.3, z),
            ]);
            mesh.triangles
                .extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
            let mut fit = hand.clone();
            center_joints(&mut fit, &mesh.positions, &mesh.triangles);
            if layer == 1 {
                for j in 0..4 {
                    assert!(fit.points[5 + j].distance(p(j as f32, 0., 0.)) < scale * 1e-5);
                }
            } else {
                assert_eq!(fit.points, hand.points);
            }
        }
    }
}
