use super::*;

pub(super) fn dispatch(args: &[String]) -> bool {
    if let Some(i) = args.iter().position(|s| s == "--glb-info") {
        info_command(args, i);
        return true;
    }
    if let Some(i) = args.iter().position(|s| s == "--export-glb") {
        export_command(args, i);
        return true;
    }
    if args
        .iter()
        .any(|s| s == "--rough-scan" || s == "--preflight")
    {
        rough_command(args);
        return true;
    }
    if args.iter().any(|arg| arg == "--list-parts") {
        landmarks_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--arp-rig") {
        arp_command(args);
        return true;
    }
    if args.iter().any(|arg| arg == "--arp-e2e") {
        arp_e2e_command(args);
        return true;
    }
    if args.iter().any(|arg| arg == "--detect-pose") {
        detect_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--auto-detect") {
        auto_detect_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--auto-detect-face") {
        annotate_command();
        return true;
    }
    false
}

// Structural summary of a GLB/glTF file: what is really inside and
// whether the viewport can load it. Answers "why is my export so
// small" without loading the model.
fn info_command(args: &[String], i: usize) {
    let path = args
        .get(i + 1)
        .filter(|value| !value.starts_with("--"))
        .map(PathBuf::from)
        .unwrap_or_else(selected_model);
    println!("{}", crate::glb_info::report(&path));
}

fn export_command(args: &[String], i: usize) {
    let result = args
        .get(i + 1)
        .ok_or_else(|| anyhow::anyhow!("--export-glb 需要新文件路径"))
        .and_then(|out| {
            model_core::export::export_glb(&selected_model(), std::path::Path::new(out))
        });
    match result {
        Ok(report) => println!("{report:#}"),
        Err(error) => {
            eprintln!("导出失败: {error:#}");
            std::process::exit(1);
        }
    }
}

fn rough_command(args: &[String]) {
    let path = selected_model();
    let result = (|| -> anyhow::Result<()> {
        let loaded = loader::load_glb(&path)?;
        println!(
            "主体 {}，顶点 {}，候选点 {}",
            loaded.parts.iter().find(|p| p.is_body).unwrap().node,
            loaded.body_mesh.positions.len(),
            loaded.landmarks.len()
        );
        if args.iter().any(|s| s == "--rough-scan") {
            loader::save_body_landmarks(&path, &loaded)?;
            runtime::configure_mediapipe()?;
            let hands = runtime::resource("runtime/models/hand_landmarker.task")
                .and_then(|task| hand_bake::run(&path, &task, None));
            let face = runtime::resource("runtime/models/face_landmarker.task")
                .and_then(|task| face_annotate::annotate_face_with_hair(&path, &task, false))
                .and_then(|anchors| {
                    faceit_landmarks::save(&path, &faceit_landmarks::map(&anchors.all))
                });
            if let Err(error) = &hands {
                eprintln!("手部粗标未完成: {error:#}");
            }
            if let Err(error) = &face {
                eprintln!("面部粗标未完成: {error:#}");
            }
            let reopened = loader::load_glb(&path)?;
            println!(
                "重开草稿: {} 骨，{}",
                reopened.skeleton.bones.len(),
                reopened.hand_note
            );
            anyhow::ensure!(
                hands.is_ok() && face.is_ok(),
                "粗标部分完成，身体草稿已保存"
            );
        }
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
}

// Headless face snapshot: render the head with the viewport's own WGPU
// pipeline and write PNG + depth + camera matrix. No window needed.
fn landmarks_command() {
    let model_path = selected_model();
    if let Err(error) = face_shot::list_parts(&model_path) {
        eprintln!("list-parts failed: {error:#}");
        std::process::exit(1);
    }
}

// S1: MediaPipe Pose 检测。离屏渲染全身正面图 → 人体检测 → 打印 33 点。
// 视口里的自动识别走同一条链路（pose_detect::pipeline）。
// 阶段 1.7：MediaPipe Pose/Hand → ARP 标记 → 网格自动检测 → 变形骨全链路。
// 只读运行，不改模型、标注和角色姿势；默认 ARP Smart 参数可用选项覆盖。
fn arp_command(args: &[String]) {
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("arp-rig failed: {error:#}");
        std::process::exit(1);
    }
    if let Err(error) = pose_detect::arp_rig_cli::run(args) {
        eprintln!("arp-rig failed: {error:#}");
        std::process::exit(1);
    }
}

// 阶段 3.7：干净离线环境端到端验收（单渲染器：检测 → 标记 → 骨架 → 蒙皮 → 预览 → 导出）。
fn arp_e2e_command(args: &[String]) {
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("arp-e2e failed: {error:#}");
        std::process::exit(1);
    }
    if let Err(error) = pose_detect::arp_e2e::run(args) {
        eprintln!("arp-e2e failed: {error:#}");
        std::process::exit(1);
    }
}

fn detect_command() {
    let model_path = selected_model();
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("detect-pose failed: {error:#}");
        std::process::exit(1);
    }
    let options = pose_detect::shot::BodyShotOptions::default();
    match pose_detect::pipeline::detect_pose(&model_path, &options) {
        Ok((frame, detections, loaded)) => {
            print!(
                "{}",
                pose_detect::pipeline::format_report(&detections, &frame, &loaded.coarse_regions)
            );
        }
        Err(error) => {
            eprintln!("detect-pose failed: {error:#}");
            std::process::exit(1);
        }
    }
}

// 视口「自动识别」用的同一条链路，命令行可单独验证。
fn auto_detect_command() {
    let model_path = selected_model();
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("auto-detect failed: {error:#}");
        std::process::exit(1);
    }
    match pose_detect::auto::run_body_detection(&model_path, |stage| println!("· {stage}")) {
        Ok(outcome) => println!(
            "识别完成 · landmark {} · 更新 {} · 保留人工 {} · 待确认 {}",
            outcome.landmarks,
            outcome.updated,
            outcome.kept_manual,
            if outcome.weak.is_empty() {
                "无".to_string()
            } else {
                outcome.weak.join("、")
            }
        ),
        Err(error) => {
            eprintln!("auto-detect failed: {error:#}");
            std::process::exit(1);
        }
    }
}

fn annotate_command() {
    let model_path = selected_model();
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("auto-detect-face failed: {error:#}");
        std::process::exit(1);
    }
    match pose_detect::face::run_face_detection(&model_path, |stage| println!("· {stage}")) {
        Ok(message) => println!("面部识别完成 · {message}"),
        Err(error) => {
            eprintln!("auto-detect-face failed: {error:#}");
            std::process::exit(1);
        }
    }
}
