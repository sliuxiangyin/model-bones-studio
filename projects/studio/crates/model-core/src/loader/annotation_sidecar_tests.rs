use super::*;
use crate::annotation::{AnnotationPoint, AnnotationSet, AnnotationSide};

fn body_point(name: &str, position: Vec3, auto: Vec3, edited: bool) -> AnnotationPoint {
    AnnotationPoint {
        set: AnnotationSet::Body,
        key: crate::annotation::body_key(name),
        index: 0,
        name: name.to_string(),
        side: AnnotationSide::Mid,
        derived: false,
        region: None,
        position,
        auto_position: auto,
        edited,
        confidence: 0.45,
        confirmed: edited,
        valid: true,
    }
}

fn candidate(id: &'static str) -> LandmarkCandidate {
    LandmarkCandidate {
        id,
        position: Vec3::ZERO,
        auto_position: Vec3::ZERO,
        edited: false,
        confidence: 0.45,
        confirmed: false,
    }
}

#[test]
fn body_sidecar_roundtrip_keeps_auto_and_edited() {
    let dir = std::env::temp_dir().join(format!("model-core-body-annot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("sample.glb");
    std::fs::write(&glb, b"fixture").unwrap();
    let points = vec![
        body_point(
            "root",
            Vec3::new(0.1, 0.2, 0.3),
            Vec3::new(0.0, 0.2, 0.3),
            true,
        ),
        body_point(
            "pelvis",
            Vec3::new(0.0, 0.1, 0.5),
            Vec3::new(0.0, 0.1, 0.5),
            false,
        ),
    ];
    let signature = "0123456789abcdef";
    write_body_annotations(&glb, signature, &points).unwrap();
    let path = crate::project::data_path(
        &glb,
        crate::project::Group::Annotations,
        crate::project::files::BODY_LANDMARKS,
    )
    .unwrap();
    let saved: BodyAnnotation = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.vertex_signature, signature);
    assert_eq!(saved.points.len(), 2);
    assert!(saved.points[0].edited);
    assert_eq!(saved.points[0].source, "manual");
    assert_eq!(saved.points[0].auto_position, Some([0.0, 0.2, 0.3]));
    assert!(!saved.points[1].edited);
    assert_eq!(saved.points[1].source, "geometry_t_pose");
    // Second write keeps a .bak of the previous sidecar.
    let backup = path.with_extension("json.bak");
    assert!(!backup.try_exists().unwrap());
    write_body_annotations(&glb, signature, &points).unwrap();
    assert!(backup.try_exists().unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn legacy_body_sidecar_uses_position_as_auto_and_restores_edits() {
    let dir = std::env::temp_dir().join(format!("model-core-body-legacy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let glb = dir.join("legacy.glb");
    std::fs::write(&glb, b"fixture").unwrap();
    let signature = 0x1234_u64;
    let legacy = format!(
        r#"{{"version":1,"vertex_signature":"{:016x}","points":[{{"id":"root","sha_position":[0.25,0.5,0.75],"confidence":0.45,"confirmed":false,"source":"geometry_t_pose"}}]}}"#,
        signature
    );
    std::fs::write(
        crate::project::data_path(
            &glb,
            crate::project::Group::Annotations,
            crate::project::files::BODY_LANDMARKS,
        )
        .unwrap(),
        legacy,
    )
    .unwrap();
    let mut landmarks = vec![candidate("root"), candidate("index_2_r")];
    restore_body_landmarks(&glb, signature, &mut landmarks).unwrap();
    assert_eq!(landmarks[0].position, Vec3::new(0.25, 0.5, 0.75));
    assert_eq!(landmarks[0].auto_position, landmarks[0].position);
    assert!(!landmarks[0].edited);
    // Saved manual edit restores both the edited position and the auto base.
    let edited = vec![body_point(
        "root",
        Vec3::new(0.3, 0.5, 0.75),
        Vec3::new(0.25, 0.5, 0.75),
        true,
    )];
    write_body_annotations(&glb, &format!("{signature:016x}"), &edited).unwrap();
    let mut restored = vec![candidate("root")];
    restore_body_landmarks(&glb, signature, &mut restored).unwrap();
    assert_eq!(restored[0].position, Vec3::new(0.3, 0.5, 0.75));
    assert_eq!(restored[0].auto_position, Vec3::new(0.25, 0.5, 0.75));
    assert!(restored[0].edited);
    let _ = std::fs::remove_dir_all(&dir);
}
