use super::*;

pub(super) fn dispatch(args: &[String]) -> bool {
    if args.iter().any(|arg| arg == "--face-pose") {
        face_pose_command(args);
        return true;
    }
    if args.iter().any(|arg| arg == "--face-annotation") {
        annotation_command(args);
        return true;
    }
    if args.iter().any(|arg| arg == "--morph-pose") {
        morph_pose_command(args);
        return true;
    }
    false
}

// P2-3 face pose acceptance: one button per key, one screenshot each,
// and an honest split between "the interface works" and "the generated
// result is good enough".
fn face_pose_command(args: &[String]) {
    let model_path = selected_model();
    let mut out_dir = None;
    let mut size = 1024_u32;
    let mut only: Option<String> = None;
    let mut cursor = args.iter().position(|arg| arg == "--face-pose").unwrap() + 1;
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
            "--only" => {
                only = value;
                cursor += 2;
            }
            _ => break,
        }
    }
    let out_dir = out_dir.unwrap_or_else(|| diagnostic_dir("face_probe_out/face_pose"));
    check_diagnostic_output(&out_dir);
    let poses = face_pose::face_poses();
    let selected: Vec<face_pose::FacePose> = match &only {
        Some(name) => poses
            .into_iter()
            .filter(|pose| pose.name == *name)
            .collect(),
        None => poses,
    };
    if selected.is_empty() {
        eprintln!("no face pose matched the requested name");
        std::process::exit(1);
    }
    let mut shots = Vec::new();
    for pose in &selected {
        let out_png = out_dir.join(format!("{}.png", pose.name));
        match face_pose::run_face_pose(&model_path, pose, &out_png, size) {
            Ok(shot) => shots.push(shot),
            Err(error) => {
                eprintln!("face pose {} failed: {error:#}", pose.name);
                std::process::exit(1);
            }
        }
    }
    print!("{}", face_pose::format_report(&shots));
}

// 标注叠加出图：把当前摆好的 FaceIt 骨网投影叠到人脸上，核对标注几何
//（尤其是嘴角那一段是折角还是弧）。默认只框嘴部。
fn annotation_command(args: &[String]) {
    let model_path = selected_model();
    let mut out = None;
    let mut size = 1024_u32;
    let mut whole_head = false;
    let mut margin = 1.35_f32;
    let mut rig = false;
    let mut cursor = args
        .iter()
        .position(|arg| arg == "--face-annotation")
        .unwrap()
        + 1;
    while cursor < args.len() {
        match args[cursor].as_str() {
            "--out" => {
                if let Some(path) = args.get(cursor + 1) {
                    out = Some(PathBuf::from(path));
                }
                cursor += 2;
            }
            "--size" => {
                if let Some(parsed) = args
                    .get(cursor + 1)
                    .and_then(|text| text.parse::<u32>().ok())
                {
                    size = parsed;
                }
                cursor += 2;
            }
            "--whole-head" => {
                whole_head = true;
                cursor += 1;
            }
            "--rig" => {
                rig = true;
                cursor += 1;
            }
            "--margin" => {
                if let Some(parsed) = args
                    .get(cursor + 1)
                    .and_then(|text| text.parse::<f32>().ok())
                {
                    margin = parsed;
                }
                cursor += 2;
            }
            _ => break,
        }
    }
    let out = out.unwrap_or_else(|| diagnostic_dir("face_probe_out").join("annotation_overlay.png"));
    check_diagnostic_output(&out);
    let options = face_annotation_overlay::AnnotationOverlayOptions {
        out_png: out,
        width: size,
        height: size,
        whole_head,
        margin,
        rig,
    };
    if let Err(error) = face_annotation_overlay::render(&model_path, &options) {
        eprintln!("face-annotation failed: {error:#}");
        std::process::exit(1);
    }
}

// P2-5 S5 验收：形态键走 GPU 顶点阶段，出图 + 语义断言。
// `--morph-pose [name ...]` 逐形出图（缺省全部 52 形）；`--morph-rest` 出一张
// 零权重基线，用来和单形图做差，确认「没激活的形确实不动」。
fn morph_pose_command(args: &[String]) {
    let model_path = selected_model();
    let mut out_dir = None;
    let mut size = 768_u32;
    let mut weight = 1.0_f32;
    let mut yaw = 0.0_f32;
    let mut pitch = 0.0_f32;
    let mut rest_only = false;
    let mut wanted: Vec<String> = Vec::new();
    let mut cursor = args.iter().position(|arg| arg == "--morph-pose").unwrap() + 1;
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
                if let Some(parsed) = value.and_then(|t| t.parse::<u32>().ok()) {
                    size = parsed;
                }
                cursor += 2;
            }
            "--weight" => {
                if let Some(parsed) = value.and_then(|t| t.parse::<f32>().ok()) {
                    weight = parsed;
                }
                cursor += 2;
            }
            "--yaw" => {
                if let Some(parsed) = value.and_then(|t| t.parse::<f32>().ok()) {
                    yaw = parsed;
                }
                cursor += 2;
            }
            "--pitch" => {
                if let Some(parsed) = value.and_then(|t| t.parse::<f32>().ok()) {
                    pitch = parsed;
                }
                cursor += 2;
            }
            "--morph-rest" => {
                rest_only = true;
                cursor += 1;
            }
            other if !other.starts_with("--") => {
                wanted.push(other.to_string());
                cursor += 1;
            }
            _ => break,
        }
    }

    let out_dir = out_dir.unwrap_or_else(|| diagnostic_dir("face_probe_out/morph"));
    check_diagnostic_output(&out_dir);
    let mut options = FaceShotOptions {
        out_png: out_dir.join("rest.png"),
        width: size,
        height: size,
        verbose: false,
        yaw,
        pitch,
        ..FaceShotOptions::default()
    };
    if rest_only {
        match face_shot::run_with_morph(&model_path, &options, &[]) {
            Ok(()) => println!("rest baseline -> {}", options.out_png.display()),
            Err(error) => {
                eprintln!("morph rest failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }

    // 形名清单直接读 sidecar，避免为了列名字额外起一个 GPU 渲染器。
    let sidecar = match crate::project::data_path(
        &model_path,
        crate::project::Group::Morphs,
        crate::project::files::FACEIT_MORPHS,
    ) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("无法定位工程数据目录: {error:#}");
            std::process::exit(1);
        }
    };
    let names: Vec<String> = match std::fs::read_to_string(&sidecar)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.get("shapes").cloned())
        .and_then(|shapes| shapes.as_array().cloned())
    {
        Some(shapes) => shapes
            .iter()
            .filter_map(|shape| {
                shape
                    .get("name")
                    .and_then(|n| n.as_str())
                    .map(str::to_string)
            })
            .collect(),
        None => {
            eprintln!(
                "morph-pose failed: 读不到形态键 sidecar {}",
                sidecar.display()
            );
            std::process::exit(1);
        }
    };
    let selected: Vec<String> = if wanted.is_empty() {
        names.clone()
    } else {
        for name in &wanted {
            if !names.contains(name) && name != model_core::face::morph::jaw_preview::SLOT {
                eprintln!("morph-pose failed: 未知形名 {name}");
                std::process::exit(1);
            }
        }
        wanted
    };
    println!("morph-pose: {} 形, weight {weight}", selected.len());
    for name in &selected {
        options.out_png = out_dir.join(format!("{name}.png"));
        match face_shot::run_with_morph(&model_path, &options, &[(name.clone(), weight)]) {
            Ok(()) => {}
            Err(error) => {
                eprintln!("morph {name} failed: {error:#}");
                std::process::exit(1);
            }
        }
    }
}
