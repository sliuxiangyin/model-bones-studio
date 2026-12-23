use super::*;
use crate::skeleton::{RigStatus, SkeletonBone};
use crate::skinning::Influence;

fn rig() -> DraftSkeleton {
    DraftSkeleton {
        status: RigStatus::Draft,
        character_height: 1.0,
        bones: vec![SkeletonBone {
            name: "head".into(),
            parent: None,
            head: Vec3::ZERO,
            tail: Vec3::Z,
            deform: true,
            axes: glam::Mat3::IDENTITY,
        }],
    }
}

fn inputs<'a>(mesh: &'a BodyMesh, skeleton: &'a DraftSkeleton) -> BindingInputs<'a> {
    BindingInputs {
        regions: None,
        mesh,
        skeleton,
        geometry: &[],
        classes: &[],
        ranges: &[],
        sheet: None,
        welded: None,
        facial: &[],
        parts: &[],
        landmarks: &[],
    }
}

#[test]
fn invalidates_for_geometry_topology_rig_class_and_solver() {
    let mesh = BodyMesh {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        triangles: vec![[0, 1, 2]],
    };
    let skeleton = rig();
    let mut input = inputs(&mesh, &skeleton);
    let solver = NearestSegmentSolver::default();
    let vertex = Vertex::bound_to_root(0);
    let key = |data: &BindingInputs<'_>| data.signature(&solver, &[vertex], &[0, 1, 2]);
    let expected = key(&input);
    let mut moved = vertex;
    moved.position[1] = f32::EPSILON;
    assert_ne!(expected, input.signature(&solver, &[moved], &[0, 1, 2]));
    assert_ne!(expected, input.signature(&solver, &[vertex], &[0, 2, 1]));
    let mut changed = rig();
    changed.bones[0].tail.x += f32::EPSILON;
    assert_ne!(expected, key(&inputs(&mesh, &changed)));
    let tuned = NearestSegmentSolver {
        smoothing_passes: 0,
        ..Default::default()
    };
    assert_ne!(expected, input.signature(&tuned, &[vertex], &[0, 1, 2]));
    let class = PartClassification {
        node: "node".into(),
        primitive: 0,
        kind: PartKind::Body,
        bone: None,
        confidence: 1.0,
        confirmed: false,
        note: String::new(),
        manual: false,
    };
    input.classes = std::slice::from_ref(&class);
    let auto = key(&input);
    let mut confirmed = class.clone();
    confirmed.confirmed = true;
    input.classes = std::slice::from_ref(&confirmed);
    assert_ne!(auto, key(&input));
}

#[test]
fn parallel_publication_rejects_stale_and_truncated_entries() -> Result<()> {
    let mesh = BodyMesh {
        positions: vec![Vec3::ZERO],
        triangles: vec![],
    };
    let skeleton = rig();
    let input = inputs(&mesh, &skeleton);
    let mut row = [Influence {
        bone: 0,
        weight: 0.0,
    }; 4];
    row[0].weight = 1.0;
    let binding = (
        SkinWeights {
            solver: "test".into(),
            palette: vec!["head".into()],
            per_vertex: vec![row],
            jaw_region: None,
        },
        (0, 0),
    );
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(format!("publish-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let path = dir.join("test.mbind");
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| storage::publish(&path, 1, &input, &binding).unwrap());
        }
    });
    assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
    assert_eq!(
        storage::read(&path, 1, &input, "test")?.0.per_vertex[0][0].weight,
        1.0
    );
    assert!(storage::read(&path, 2, &input, "test").is_err());
    std::fs::write(&path, b"truncated")?;
    assert!(storage::read(&path, 1, &input, "test").is_err());
    std::fs::remove_file(path)?;
    std::fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn invalid_weights_are_rejected_even_if_checksum_passes() {
    let mesh = BodyMesh {
        positions: vec![Vec3::ZERO],
        triangles: vec![],
    };
    let skeleton = rig();
    let input = inputs(&mesh, &skeleton);
    let mut weights = SkinWeights {
        solver: "test".into(),
        palette: vec!["head".into()],
        per_vertex: vec![
            [Influence {
                bone: 0,
                weight: 0.0,
            }; 4],
        ],
        jaw_region: None,
    };
    weights.per_vertex[0][0].weight = 1.0;
    storage::validate_weights(&input, &weights).unwrap();
    weights.per_vertex[0][3].bone = 1;
    assert!(storage::validate_weights(&input, &weights).is_err());
    weights.per_vertex[0][3].bone = 0;
    for w in [f32::NAN, f32::INFINITY, -0.1, 0.5] {
        weights.per_vertex[0][0].weight = w;
        assert!(storage::validate_weights(&input, &weights).is_err());
    }
    weights.per_vertex[0][1].weight = 0.5;
    assert!(storage::validate_weights(&input, &weights).is_err());
}
