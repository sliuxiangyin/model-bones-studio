use std::num::NonZeroU32;

use mediapipe::{Confidence, FaceLandmarker, Image, ModelSource};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let model = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| {
            r"D:\code\model-bones-studio\assets\characters\face_probe_out\face_landmarker.task".to_string()
        });
    let image_path = args.get(2).cloned().unwrap_or_else(|| {
        r"D:\code\model-bones-studio\assets\characters\face_probe_out\rust_face_front.png".to_string()
    });

    let mut landmarker = FaceLandmarker::builder(ModelSource::path(model.as_str()))
        .num_faces(NonZeroU32::new(1).unwrap())
        .min_face_detection_confidence(Confidence::new(0.5)?)
        .build()?;
    let image = Image::from_file(image_path.as_str())?;
    let result = landmarker.detect(&image)?;

    println!("faces: {}", result.landmarks.len());
    if let Some(lm) = result.landmarks.first() {
        println!("landmarks: {}", lm.len());
        for i in [468usize, 473, 33, 263, 4, 152] {
            if let Some(point) = lm.get(i) {
                println!("  idx{i}: {point:?}");
            }
        }
    } else {
        println!("NO FACE");
    }
    Ok(())
}
