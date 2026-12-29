use super::*;

fn point(name: &str, p: Vec3) -> AnnotationPoint {
    let face = TABLE.iter().any(|s| s.name == name);
    AnnotationPoint {
        set: if face {
            AnnotationSet::Face
        } else {
            AnnotationSet::Body
        },
        key: name.into(),
        name: name.into(),
        position: p,
        auto_position: p,
        side: AnnotationSide::Mid,
        valid: true,
        index: 0,
        derived: false,
        region: face.then(|| face_region(name)),
        edited: false,
        confidence: 1.,
        confirmed: false,
    }
}

#[derive(Default)]
struct Fixture(Vec<Vec3>, Vec<u32>);
impl Fixture {
    fn data(&self) -> (&[Vec3], &[u32]) {
        (&self.0, &self.1)
    }
    fn slab(&mut self, center: Vec3, r: Vec3) {
        let base = self.0.len() as u32;
        for k in 0..8 {
            let sign = |i| if k & i == 0 { -1. } else { 1. };
            self.0
                .push(center + r * Vec3::new(sign(1), sign(2), sign(4)));
        }
        for [a, b, c, d] in [
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ] {
            self.1.extend([a, b, c, a, c, d].map(|v| base + v));
        }
    }
}

#[test]
fn anterior_chest_and_repeat() {
    let mut f = Fixture::default();
    f.slab(Vec3::ZERO, Vec3::splat(0.1));
    let g = Geometry::new(f.data(), f.data());
    let mut p = point("chest", Vec3::NEG_Y * 0.095);
    for _ in 0..2 {
        let Fit::Candidate(q) = g.fit(&p, &[]) else {
            panic!()
        };
        assert!(q.length() < 1e-6);
        p.position = q;
    }
}

#[test]
fn chest_ignores_local_front_bulge() {
    let mut f = Fixture::default();
    for x in [-0.06, 0., 0.06] {
        let extra = if x == 0. { 0.03 } else { 0. };
        f.slab(Vec3::new(x, -extra, 0.), Vec3::new(0.03, 0.1 + extra, 0.1));
    }
    let g = Geometry::new(f.data(), f.data());
    let Fit::Candidate(q) = g.fit(&point("chest", Vec3::NEG_Y * 0.08), &[]) else {
        panic!()
    };
    assert!(q.length() < 1e-6);
}

#[test]
fn reject_second_forward_facing_lid_surface() {
    let mut f = Fixture::default();
    for y in [0.1, 0.103] {
        f.slab(Vec3::Y * y, Vec3::splat(0.1));
    }
    let g = Geometry::new(f.data(), f.data());
    assert!(matches!(
        g.fit(&point("lid_upper_mid", Vec3::NEG_Y * 0.001), &[]),
        Fit::Uncertain(_)
    ));
}

#[test]
fn separate_shells_and_nested_walls() {
    let mut f = Fixture::default();
    for y in [-0.1, 0.1] {
        f.slab(Vec3::Y * y, Vec3::splat(0.07));
    }
    let p = point("spine_01", Vec3::ZERO);
    assert!(matches!(
        Geometry::new(f.data(), f.data()).fit(&p, &[]),
        Fit::Uncertain(_)
    ));
    f.slab(Vec3::ZERO, Vec3::splat(0.19));
    assert!(matches!(
        Geometry::new(f.data(), f.data()).fit(&p, &[]),
        Fit::Uncertain(_)
    ));
}

#[test]
fn rotated_finger_uses_chain_not_world_depth() {
    let mut f = Fixture::default();
    f.slab(Vec3::ZERO, Vec3::new(0.008, 0.04, 0.008));
    let g = Geometry::new(f.data(), f.data());
    let p = point("index_2_l", Vec3::new(0.003, 0.005, -0.007));
    let chain = [
        point("index_1_l", Vec3::NEG_Y * 0.02),
        point("index_3_l", Vec3::Y * 0.02),
    ];
    let Fit::Candidate(q) = g.fit(&p, &chain) else {
        panic!()
    };
    assert!(q.distance(Vec3::Y * 0.005) < 1e-6);
    assert!(matches!(g.fit(&p, &[]), Fit::Uncertain(_)));
}

#[test]
fn face_projects_to_triangle_interior_only_on_face_mesh() {
    let mut f = Fixture::default();
    f.slab(Vec3::Y * 0.1, Vec3::splat(0.1));
    let p = point("nose_tip", Vec3::new(0.013, -0.004, 0.021));
    let g = Geometry::new((&[], &[]), f.data());
    let Fit::Candidate(q) = g.fit(&p, &[]) else {
        panic!()
    };
    assert!(q.distance(p.position.with_y(0.)) < 1e-6);
    assert!(matches!(
        Geometry::new(f.data(), (&[], &[])).fit(&p, &[]),
        Fit::Uncertain(_)
    ));
    f.slab(Vec3::NEG_Y * 0.02, Vec3::splat(0.008));
    let g = Geometry::new(f.data(), f.data());
    assert!(matches!(
        g.fit(&point("nose_tip", Vec3::NEG_Y * 0.001), &[]),
        Fit::Uncertain(_)
    ));
}

#[test]
fn reject_wrong_lid_lip_distance_and_normal() {
    let mut f = Fixture::default();
    f.slab(Vec3::Y * 0.1, Vec3::splat(0.1));
    let g = Geometry::new(f.data(), f.data());
    for (up, down) in [
        ("lid_upper_mid", "lid_lower_mid"),
        ("lip_upper_center", "lip_lower_center"),
    ] {
        let p = point(up, Vec3::Y * 0.002);
        assert!(matches!(
            g.fit(&p, &[point(down, Vec3::Z * 0.001)]),
            Fit::Uncertain(_)
        ));
        for y in [-0.008, 0.201] {
            assert!(matches!(
                g.fit(&point(up, Vec3::Y * y), &[]),
                Fit::Uncertain(_)
            ));
        }
    }
}

#[test]
fn invalid_faces_and_controls_never_move() {
    let g = Geometry::new((&[Vec3::ZERO], &[0, 0, 0, 1, 9, 2, 3]), (&[], &[]));
    for name in ["root", "eye_l", "jaw_pivot"] {
        assert_eq!(g.fit(&point(name, Vec3::ZERO), &[]), Fit::Skip);
    }
    for p in [Vec3::ZERO, Vec3::NAN] {
        assert!(matches!(g.fit(&point("chest", p), &[]), Fit::Uncertain(_)));
    }
}

#[test]
fn structural_warnings_are_not_geometric_edits() {
    let g = Geometry::new((&[], &[]), (&[], &[]));
    let p = [
        point("pelvis", Vec3::ZERO),
        point("spine_01", Vec3::Z),
        point("spine_02", Vec3::Z),
        point("hip_l", Vec3::X),
        point("hip_r", Vec3::NEG_X),
        point("knee_l", Vec3::X - Vec3::Z),
        point("knee_r", Vec3::NEG_X - Vec3::Z * 0.4),
    ];
    let issues = g.structural_warnings(&p);
    for i in [1, 2, 5, 6] {
        assert!(issues.iter().any(|v| v.0 == i));
    }
}

fn palm() -> [AnnotationPoint; 8] {
    [
        point("wrist_l", Vec3::ZERO),
        point("index_1_l", Vec3::new(0.08, -0.03, 0.)),
        point("middle_1_l", Vec3::new(0.08, -0.01, 0.)),
        point("ring_1_l", Vec3::new(0.08, 0.01, 0.)),
        point("pinky_1_l", Vec3::new(0.08, 0.03, 0.)),
        point("middle_2_l", Vec3::new(0.11, -0.01, 0.)),
        point("thumb_1_l", Vec3::new(0.04, -0.035, 0.)),
        point("thumb_2_l", Vec3::new(0.05, -0.06, 0.)),
    ]
}

#[test]
fn palm_keeps_spacing_and_rejects_disordered_or_crowded_roots() {
    let mut f = Fixture::default();
    f.slab(Vec3::Z * 0.005, Vec3::new(0.1, 0.06, 0.01));
    let g = Geometry::new(f.data(), f.data());
    let mut hand = palm();
    for i in [2, 6] {
        let Fit::Candidate(q) = g.fit(&hand[i], &hand) else {
            panic!()
        };
        assert!(q.distance(hand[i].position.with_z(0.005)) < 1e-6);
    }
    hand[3].position.y = -0.015;
    assert!(matches!(g.fit(&hand[2], &hand), Fit::Uncertain(_)));
    hand[3].position.y = -0.002;
    assert!(matches!(g.fit(&hand[2], &hand), Fit::Uncertain(_)));
    hand[1].valid = false;
    assert!(matches!(g.fit(&hand[6], &hand), Fit::Uncertain(_)));
}

#[test]
fn exterior_mcp_requires_same_finger_depth_and_single_layer() {
    let mut f = Fixture::default();
    f.slab(Vec3::Z * 0.013, Vec3::new(0.1, 0.06, 0.01));
    let g = Geometry::new(f.data(), f.data());
    let mut hand = palm();
    assert!(matches!(g.fit(&hand[2], &hand), Fit::Uncertain(_)));
    hand[5].position.z = 0.013;
    let Fit::Candidate(q) = g.fit(&hand[2], &hand) else {
        panic!()
    };
    assert!(q.distance(hand[2].position.with_z(0.013)) < 1e-6);
    hand[7].position.z = 0.013;
    assert!(matches!(g.fit(&hand[6], &hand), Fit::Uncertain(_)));
    f.slab(Vec3::Z * 0.0015, Vec3::new(0.1, 0.06, 0.001));
    let g = Geometry::new(f.data(), f.data());
    assert!(matches!(g.fit(&hand[2], &hand), Fit::Uncertain(_)));
}

#[test]
#[ignore = "requires local character meshes and landmark sidecars"]
fn real_finger_roots() -> anyhow::Result<()> {
    use crate::annotation::{FINGER_CHAINS, body_annotation_points};
    for name in ["role-1_export.glb", "nren-12_preview.glb"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../workspace/characters")
            .join(name);
        let model = crate::loader::load_glb(&path)?;
        let body = &model.body_mesh;
        let skin = (&body.positions[..], body.triangles.as_flattened());
        let geo = Geometry::character(skin, skin);
        let points = body_annotation_points(&model.landmarks);
        for hand in FINGER_CHAINS.chunks_exact(5) {
            let mut mcp = 0;
            let mut thumb = false;
            for (i, chain) in hand.iter().enumerate() {
                let p = points.iter().find(|p| p.name == chain[1]).unwrap();
                let fit = geo.fit(p, &points);
                assert_ne!(fit, Fit::Skip, "{name} {}", p.name);

                if let Fit::Candidate(q) = fit {
                    assert!(q.is_finite() && q.distance(p.position) < 0.02 * geo.scale);
                    println!(
                        "{} {:.2} mm normalized",
                        p.name,
                        q.distance(p.position) * 1000. / geo.scale
                    );
                    if i == 0 {
                        thumb = true;
                    } else {
                        mcp += 1;
                    }
                }
            }
            println!("{name} {} MCP {mcp}/4 thumb {thumb}", hand[0][0]);
            assert_eq!(mcp, 4, "{name} {}", hand[0][0]);
            if name == "nren-12_preview.glb" || hand[0][0] == "wrist_l" {
                assert!(thumb);
            }
        }
    }
    Ok(())
}
