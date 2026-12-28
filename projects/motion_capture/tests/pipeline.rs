use std::path::PathBuf;

use motion_capture::{Detector, DetectorConfig};

fn config() -> DetectorConfig {
    DetectorConfig::from_bundled_models().expect("bundled models must resolve from the crate root")
}

fn sample_face_image() -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("assets")
        .join("characters")
        .join("face_probe_out")
        .join("rust_face_front.png");
    path.is_file().then_some(path)
}

#[test]
fn blank_frame_runs_all_tasks_and_forces_monotonic_timestamps() {
    let mut detector = Detector::new(config()).unwrap();
    let rgba = vec![0u8; 64 * 64 * 4];
    let first = detector.detect(&rgba, 64, 64, 0).unwrap();
    assert_eq!(first.timestamp_ms, 0);
    assert!(first.poses.is_empty());
    assert!(first.hands.is_empty());
    assert!(first.faces.is_empty());
    // Same timestamp again: the detector must bump it so MediaPipe VIDEO mode accepts it.
    let second = detector.detect(&rgba, 64, 64, 0).unwrap();
    assert_eq!(second.timestamp_ms, 1);
}

#[test]
fn face_image_yields_landmarks_and_blendshapes_across_frames() {
    let Some(path) = sample_face_image() else {
        eprintln!("skip: sample image missing");
        return;
    };
    let image = image::open(&path).unwrap().to_rgba8();
    let (width, height) = image.dimensions();
    let mut detector = Detector::new(config()).unwrap();
    let first = detector.detect(image.as_raw(), width, height, 0).unwrap();
    assert_eq!(first.faces.len(), 1, "expected exactly one face");
    assert_eq!(first.faces[0].landmarks.len(), 478);
    assert!(first.faces[0].blendshapes.len() >= 52);
    assert!(first.faces[0].blendshapes.iter().any(|b| b.name.as_deref() == Some("jawOpen")));
    let second = detector.detect(image.as_raw(), width, height, 0).unwrap();
    assert_eq!(second.timestamp_ms, 1);
    assert_eq!(second.faces.len(), 1);
}

#[test]
fn wrong_buffer_size_is_rejected() {
    let mut detector = Detector::new(config()).unwrap();
    let err = detector.detect(&[0u8; 10], 64, 64, 0).unwrap_err();
    assert!(err.to_string().contains("RGBA buffer"));
}
