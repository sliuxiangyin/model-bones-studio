use glam::{Mat3, Vec3};
use model_core::{
    loader::{load_glb_profiled, load_glb_with_solver},
    pose::{PoseState, RigBind, compute_joint_matrices, cpu_skin, palette_to_bone_indices},
    skeleton::{DraftSkeleton, RigStatus, SkeletonBone},
    skinning::{BodyMesh, Influence, NearestSegmentSolver, SkinWeights, WeightSolver},
};
use std::path::Path;

// The inner hand surface sits next to an unrelated thigh surface. The
// nearest bone to the leg vertex is also a hand bone, even with no fingers.
#[test]
fn hanging_hand_and_thigh_stay_separate() {
    for scale in [0.01, 1., 100.] {
        for fingers in [false, true] {
            let p = |x, z| Vec3::new(x, 0., z) * scale;
            let mut bones = vec![];
            let mut bone = |name: &str, head, tail| {
                bones.push(SkeletonBone {
                    name: name.into(),
                    parent: None,
                    head,
                    tail,
                    axes: Mat3::IDENTITY,
                    deform: true,
                })
            };
            bone("pelvis", p(0., 0.), p(0., 1.));
            for (side, x) in [("l", 1.), ("r", -1.)] {
                for (i, name) in ["thigh", "shin", "foot", "toe"].iter().enumerate() {
                    let z = -(i as f32) * 4.;
                    bone(&format!("{name}_{side}"), p(x, z), p(x, z - 4.));
                }
            }
            bone("forearm_l", p(2., 3.), p(2., 0.));
            bone("hand_l", p(2., 0.), p(2., -1.));
            if fingers {
                for i in 1..=3 {
                    let z = -1. - (i - 1) as f32 * 0.3;
                    bone(&format!("index_0{i}_l"), p(2., z), p(2., z - 0.3));
                }
            }
            let skeleton = DraftSkeleton {
                status: RigStatus::Draft,
                character_height: 20. * scale,
                bones,
            };
            let mesh = BodyMesh {
                positions: vec![
                    p(2., 0.75),
                    p(2.1, 0.),
                    p(2., -1.),
                    p(1.8, -1.9),
                    p(1.79, -1.9),
                    p(1.7, -1.),
                    p(1.4, -2.),
                ],
                triangles: vec![[0, 1, 2], [1, 2, 3], [4, 5, 6]],
            };
            let weights = NearestSegmentSolver::default()
                .solve(&mesh, &skeleton)
                .unwrap();
            let names = |v: usize| {
                weights.per_vertex[v]
                    .iter()
                    .filter(|i| i.weight > 0.)
                    .map(|i| weights.palette[i.bone as usize].as_str())
                    .collect::<Vec<_>>()
            };
            assert_eq!(names(3)[0], if fingers { "index_03_l" } else { "hand_l" });
            assert!(
                names(3)
                    .iter()
                    .all(|n| *n == "hand_l" || n.starts_with("index_"))
            );
            assert_eq!(names(4), ["thigh_l"]);
            assert!(names(1).contains(&"forearm_l"));
        }
    }
}

const ASSETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../workspace/characters");

#[test]
#[ignore = "requires local role-1 GLBs and landmarks"]
fn raised_hand_motion() {
    for (file, fingers) in [("role-1_export.glb", true), ("role-1.glb", false)] {
        // Profile always runs the adaptive solver without reading/writing cache.
        let (loaded, _) = load_glb_profiled(&Path::new(ASSETS).join(file)).unwrap();
        let bind = RigBind::build(&loaded.skeleton);
        let mesh = &loaded.body_mesh;
        let weights = &loaded.weights;
        let map = palette_to_bone_indices(&bind, weights);
        for (side, sign, vertices) in [
            ("l", 1., [13664, 15523, 15475, 15341, 15215]),
            ("r", -1., [19112, 25996, 20957, 20838, 20552]),
        ] {
            let hand = bind.bone_index(&format!("hand_{side}")).unwrap();
            let arm = bind.bone_index(&format!("upper_arm_{side}")).unwrap();
            let mut pose = PoseState::rest(bind.bone_count());
            pose.apply_world_delta(&bind, arm, Mat3::from_rotation_y(-sign * 1.2));
            let joints = compute_joint_matrices(&bind, &pose);
            let posed = cpu_skin(mesh, weights, &joints, &map);
            if fingers {
                // Reproduce the original diagnostic: proximity to the actual bind
                // segments, independently of the solver's own candidate region.
                let segments: Vec<_> = loaded
                    .skeleton
                    .bones
                    .iter()
                    .filter(|bone| {
                        bone.name.ends_with(&format!("_{side}"))
                            && bone.name_id().is_some_and(|id| id.is_finger())
                    })
                    .collect();
                let mut count = 0;
                for (v, &p) in mesh.positions.iter().enumerate() {
                    if !segments.iter().any(|bone| {
                        let axis = bone.tail - bone.head;
                        let t = (p - bone.head).dot(axis) / axis.length_squared();
                        p.distance(bone.head + axis * t.clamp(0., 1.)) <= 0.012
                    }) {
                        continue;
                    }
                    count += 1;
                    for inf in weights.per_vertex[v].iter().filter(|i| i.weight > 0.) {
                        let name = weights.palette[inf.bone as usize].as_str();
                        assert!(
                            !matches!(name, "root" | "pelvis" | "thigh_l" | "thigh_r"),
                            "{file} v{v}: {name}"
                        );
                    }
                    assert!(
                        posed[v].distance(joints[hand].transform_point3(p))
                            < loaded.skeleton.character_height * 1e-5,
                        "{file} v{v}"
                    );
                }
                eprintln!("{file} {side}: {count} vertices within 12 mm of fingers");
                assert!(count > 1000);
            }
            for (digit, v) in ["thumb", "index", "middle", "ring", "pinky"]
                .into_iter()
                .zip(vertices)
            {
                let p = mesh.positions[v];
                let expected = joints[hand].transform_point3(p);
                let owner = &weights.palette[weights.per_vertex[v][0].bone as usize];
                let dz = posed[v].z - p.z;
                let error = expected.distance(posed[v]);
                eprintln!("{file} v{v} {owner} dz={dz:.6} error={error:.8}");
                let name = if fingers {
                    format!("{digit}_03_{side}")
                } else {
                    format!("hand_{side}")
                };
                assert_eq!(owner, &name);
                assert!(dz > loaded.skeleton.character_height * 0.1);
                assert!(error < loaded.skeleton.character_height * 1e-5);
            }
        }
    }
}

struct WrongOwner;
impl WeightSolver for WrongOwner {
    fn name(&self) -> &'static str {
        "pelvis only"
    }
    fn solve(&self, mesh: &BodyMesh, skeleton: &DraftSkeleton) -> Result<SkinWeights, String> {
        let mut weights = NearestSegmentSolver::default().solve(mesh, skeleton)?;
        let pelvis = weights.palette.iter().position(|s| s == "pelvis").unwrap() as u16;
        let mut slot = [Influence {
            bone: 0,
            weight: 0.,
        }; 4];
        slot[0] = Influence {
            bone: pelvis,
            weight: 1.,
        };
        weights.per_vertex.fill(slot);
        Ok(weights)
    }
}

#[test]
#[ignore = "requires local role-1_export GLB and finger joints"]
fn finger_refinement_recovers_missing_hand_influence() {
    let loaded =
        load_glb_with_solver(&Path::new(ASSETS).join("role-1_export.glb"), &WrongOwner).unwrap();
    let weights = &loaded.weights;
    assert_eq!(
        weights.palette[weights.per_vertex[15215][0].bone as usize],
        "pinky_03_l"
    );
}
