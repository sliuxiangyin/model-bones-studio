use super::*;

pub(super) fn dispatch(args: &[String]) -> bool {
    if let Some(index) = args.iter().position(|arg| arg == "--hand-probe") {
        probe_command(args, index);
        return true;
    }
    if args.iter().any(|arg| arg == "--bake-hands") || args.iter().any(|arg| arg == "--show-hands")
    {
        bake_command(args);
        return true;
    }
    if args.iter().any(|arg| arg == "--finger-pose") {
        finger_pose_command(args);
        return true;
    }
    if args.iter().any(|arg| arg == "--stretch") {
        stretch_command(args);
        return true;
    }
    false
}

// P2-7 hand-landmarker FFI probe: run the bundled libmediapipe.dll hand
// landmarker on one rendered hand image and print the 21 landmarks as
// JSON. This is the consistency gate that pins the hand FFI ABI to the
// pip mediapipe results before any bone work builds on it.
fn probe_command(args: &[String], index: usize) {
    let mut image_path: Option<PathBuf> = None;
    let mut model_path = None;
    let mut cursor = index + 1;
    if let Some(next) = args.get(cursor) {
        if !next.starts_with("--") {
            image_path = Some(PathBuf::from(next));
            cursor += 1;
        }
    }
    while cursor < args.len() {
        let flag = args[cursor].as_str();
        let value = args.get(cursor + 1).cloned();
        match flag {
            "--model" => {
                if let Some(path) = value {
                    model_path = Some(PathBuf::from(path));
                }
                cursor += 2;
            }
            other => {
                eprintln!("unknown --hand-probe flag: {other}");
                std::process::exit(1);
            }
        }
    }
    let Some(image_path) = image_path else {
        eprintln!("usage: --hand-probe <image.png> [--model <task>]");
        std::process::exit(1);
    };
    let model_path = model_path.unwrap_or_else(|| resource_path("runtime/models/hand_landmarker.task"));
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("hand-probe failed: {error:#}");
        std::process::exit(1);
    }
    match hand_landmarker::detect_png(&image_path, &model_path) {
        Ok(detection) => println!("{}", hand_landmarker::format_detection(&detection)),
        Err(error) => {
            eprintln!("hand-probe failed: {error:#}");
            std::process::exit(1);
        }
    }
}

// P2-7 手部关节烘焙：渲染两只手的掌侧图 → MediaPipe 21 点 → 深度回投影 →
// 写 <模型名>_hand_joints.json。`--show-hands` 只读缓存、不渲染。
fn bake_command(args: &[String]) {
    let print_only = args.iter().any(|arg| arg == "--show-hands");
    let mut model_path = None;
    let mut task_path = None;
    let mut out_dir = None;
    let mut cursor = 1;
    while cursor < args.len() {
        let flag = args[cursor].as_str();
        let value = args.get(cursor + 1).cloned();
        match flag {
            "--model" => {
                if let Some(path) = value {
                    model_path = Some(PathBuf::from(path));
                }
                cursor += 2;
            }
            "--task" => {
                if let Some(path) = value {
                    task_path = Some(PathBuf::from(path));
                }
                cursor += 2;
            }
            "--out" => {
                out_dir = Some(value.map(PathBuf::from));
                cursor += 2;
            }
            _ => cursor += 1,
        }
    }
    let model_path = model_path.unwrap_or_else(selected_model);
    let outcome = if print_only {
        hand_bake::print_sidecar(&model_path)
    } else {
        let task_path = task_path.unwrap_or_else(|| resource_path("runtime/models/hand_landmarker.task"));
        let out_dir = out_dir.unwrap_or_else(|| Some(diagnostic_dir("hand_probe_out/bake")));
        if let Some(path) = &out_dir {
            check_diagnostic_output(path);
        }
        hand_bake::run(&model_path, &task_path, out_dir)
    };
    if let Err(error) = outcome {
        eprintln!("hand bake failed: {error:#}");
        std::process::exit(1);
    }
}

// P2-7 出图验收：两只手 × 张开/握拳/点指/对掌，各一张图。
// 姿态与探针判定同源（`pose::finger_pose`），图里看到的弯折就是探针量到的。
//
// 默认机位是**掌侧**（pitch −90，从手下方往上看）：这只手的掌心朝 −Z，
// pitch +90 拍到的是手背——对掌时拇指整根躲到手掌后面，图里根本看不到，
// 等于最关键的那个姿态没有视觉验收。`--pitch 90` 可以改回背侧。
fn finger_pose_command(args: &[String]) {
    let model_path = selected_model();
    let mut out_dir = None;
    let mut size = 1024_u32;
    let mut only: Option<String> = None;
    let mut pitch = -90.0_f32;
    let mut yaw = 0.0_f32;
    let mut cursor = args.iter().position(|arg| arg == "--finger-pose").unwrap() + 1;
    while cursor < args.len() {
        let flag = args[cursor].as_str();
        let value = args.get(cursor + 1).cloned();
        match flag {
            "--out" => {
                if let Some(path) = value {
                    out_dir = Some(PathBuf::from(path));
                }
                cursor += 2;
            }
            "--size" => {
                if let Some(parsed) = value.and_then(|text| text.parse::<u32>().ok()) {
                    size = parsed;
                }
                cursor += 2;
            }
            "--kind" => {
                only = value;
                cursor += 2;
            }
            "--pitch" => {
                if let Some(parsed) = value.and_then(|text| text.parse::<f32>().ok()) {
                    pitch = parsed;
                }
                cursor += 2;
            }
            "--yaw" => {
                if let Some(parsed) = value.and_then(|text| text.parse::<f32>().ok()) {
                    yaw = parsed;
                }
                cursor += 2;
            }
            other => {
                eprintln!("unknown --finger-pose flag: {other}");
                std::process::exit(1);
            }
        }
    }
    let out_dir = out_dir.unwrap_or_else(|| diagnostic_dir("hand_probe_out/finger_pose"));
    check_diagnostic_output(&out_dir);
    let loaded = match loader::load_glb(&model_path) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("finger-pose failed: {error:#}");
            std::process::exit(1);
        }
    };
    if loaded.hands.is_none() {
        eprintln!("finger-pose failed: {}", loaded.hand_note);
        std::process::exit(1);
    }
    let bind = pose::RigBind::build(&loaded.skeleton);
    let kinds: Vec<pose::FingerPoseKind> = pose::FingerPoseKind::all()
        .into_iter()
        .filter(|kind| only.as_deref().is_none_or(|name| name == kind.name()))
        .collect();
    if kinds.is_empty() {
        eprintln!("no finger pose matched the requested --kind");
        std::process::exit(1);
    }
    for (left, side) in [(true, "left"), (false, "right")] {
        let Some((center, radius)) =
            hand_bake::hand_frame(&loaded.body_mesh.positions, &loaded.skeleton, left)
        else {
            eprintln!("finger-pose: no hand geometry for {side}");
            continue;
        };
        for kind in &kinds {
            let out_png = out_dir.join(format!("{side}_{}.png", kind.name()));
            let options = FaceShotOptions {
                out_png: out_png.clone(),
                width: size,
                height: size,
                include: loaded
                    .parts
                    .iter()
                    .filter(|part| part.is_body)
                    .take(1)
                    .map(|part| part.node.clone())
                    .collect(),
                with_hair: false,
                all: false,
                verbose: false,
                yaw,
                pitch,
                margin: 1.15,
                frame_center: Some(center),
                frame_radius: Some(radius),
                ..FaceShotOptions::default()
            };
            let posed = pose::finger_pose(&bind, *kind, left);
            match face_shot::run_with_pose(&model_path, &options, &posed) {
                Ok(()) => println!(
                    "{side} {} ({}) -> {}",
                    kind.name(),
                    kind.label(),
                    out_png.display()
                ),
                Err(error) => {
                    eprintln!("finger pose {side}/{} failed: {error:#}", kind.name());
                    std::process::exit(1);
                }
            }
        }
    }
}

// 排查入口：把某个手指姿态下的拉伸三角形列出来（定位薄楔/拉丝）。
fn stretch_command(args: &[String]) {
    let model_path = selected_model();
    let mut kind = pose::FingerPoseKind::Point;
    let mut left = true;
    let mut cursor = args.iter().position(|arg| arg == "--stretch").unwrap() + 1;
    while cursor < args.len() {
        let flag = args[cursor].as_str();
        let value = args.get(cursor + 1).cloned();
        match flag {
            "--kind" => {
                if let Some(name) = &value {
                    kind = *pose::FingerPoseKind::all()
                        .iter()
                        .find(|candidate| candidate.name() == name)
                        .unwrap_or(&pose::FingerPoseKind::Point);
                }
                cursor += 2;
            }
            "--right" => {
                left = false;
                cursor += 1;
            }
            "--left" => {
                left = true;
                cursor += 1;
            }
            other => {
                eprintln!("unknown --stretch flag: {other}");
                std::process::exit(1);
            }
        }
    }
    let loaded = match loader::load_glb(&model_path) {
        Ok(loaded) => loaded,
        Err(error) => {
            eprintln!("stretch audit failed: {error:#}");
            std::process::exit(1);
        }
    };
    let bind = pose::RigBind::build(&loaded.skeleton);
    let posed = pose::finger_pose(&bind, kind, left);
    print!(
        "{}",
        pose::debug_stretch(&bind, &loaded.body_mesh, &loaded.weights, &posed, 12)
    );
}
