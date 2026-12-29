use super::*;

pub(super) fn dispatch(args: &[String]) -> bool {
    if let Some(index) = args.iter().position(|arg| arg == "--face-shot") {
        face_shot_command(args, index);
        return true;
    }
    false
}

fn face_shot_command(args: &[String], index: usize) {
    let model_path = selected_model();
    let mut options = FaceShotOptions::default();
    let mut cursor = index + 1;
    if let Some(next) = args.get(cursor).filter(|arg| !arg.starts_with("--")) {
        options.out_png = PathBuf::from(next);
        cursor += 1;
    } else {
        options.out_png = diagnostic_dir("face_probe_out").join("face_shot.png");
    }
    while cursor < args.len() {
        let flag = args[cursor].as_str();
        let value = args.get(cursor + 1).cloned();
        match flag {
            "--size" => {
                if let Some(size) = value.and_then(|text| text.parse::<u32>().ok()) {
                    options.width = size;
                    options.height = size;
                }
                cursor += 2;
            }
            "--include" => {
                if let Some(list) = value {
                    options.include = list
                        .split(',')
                        .map(|name| name.trim().to_string())
                        .filter(|name| !name.is_empty())
                        .collect();
                }
                cursor += 2;
            }
            "--with-hair" => {
                options.with_hair = true;
                cursor += 1;
            }
            "--all" => {
                options.all = true;
                cursor += 1;
            }
            "--yaw" => {
                if let Some(degrees) = value.and_then(|text| text.parse::<f32>().ok()) {
                    options.yaw = degrees.to_radians();
                }
                cursor += 2;
            }
            "--pitch" => {
                if let Some(degrees) = value.and_then(|text| text.parse::<f32>().ok()) {
                    options.pitch = degrees.to_radians();
                }
                cursor += 2;
            }
            "--depth" => {
                if let Some(path) = value {
                    options.out_depth = Some(PathBuf::from(path));
                }
                cursor += 2;
            }
            "--meta" => {
                if let Some(path) = value {
                    options.out_meta = Some(PathBuf::from(path));
                }
                cursor += 2;
            }
            // Explicit scene-space framing, e.g. one hand:
            //   --center 1.8774,5.0621,-0.0288 --radius 0.45
            "--center" => {
                if let Some(point) = value.and_then(|text| parse_vec3(&text)) {
                    options.frame_center = Some(point);
                }
                cursor += 2;
            }
            "--radius" => {
                if let Some(radius) = value.and_then(|text| text.parse::<f32>().ok()) {
                    options.frame_radius = Some(radius);
                }
                cursor += 2;
            }
            "--margin" => {
                if let Some(margin) = value.and_then(|text| text.parse::<f32>().ok()) {
                    options.margin = margin;
                }
                cursor += 2;
            }
            other => {
                eprintln!("unknown --face-shot flag: {other}");
                std::process::exit(1);
            }
        }
    }
    check_diagnostic_output(&options.out_png);
    for path in options.out_depth.iter().chain(options.out_meta.iter()) {
        check_diagnostic_output(path);
    }
    if let Err(error) = face_shot::run(&model_path, &options) {
        eprintln!("face shot failed: {error:#}");
        std::process::exit(1);
    }
}
