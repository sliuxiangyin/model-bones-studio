use std::num::NonZeroU32;

use mediapipe::{Confidence, FaceLandmarker, Image, ModelSource};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (model, image_path) = match args.as_slice() {
        [model, image] => (model.clone(), image),
        [image] => {
            let exe = std::env::current_exe()?;
            let model = exe.ancestors().skip(1).take(6)
                .map(|root| root.join("runtime/models/face_landmarker.task"))
                .find(|path| path.is_file())
                .ok_or("找不到 runtime/models/face_landmarker.task，请显式提供模型和图片路径")?;
            (model.to_str().ok_or("模型路径不是 UTF-8")?.to_owned(), image)
        }
        _ => return Err("用法：mediapipe_probe [模型.task] <图片路径>".into()),
    };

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
