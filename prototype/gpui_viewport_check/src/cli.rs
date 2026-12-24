use std::path::PathBuf;

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use crate::{
    app::StudioPrototype,
    face, face_annotate, face_annotation_overlay, face_bones, face_pose, face_shot,
    faceit_landmarks, hand_bake, pose_detect,
    hand_landmarker, loader, pipeline, pose, runtime,
    face_shot::FaceShotOptions,
    ui::palette,
};

fn selected_model() -> PathBuf {
    runtime::model_path().unwrap_or_else(|error| { eprintln!("{error:#}"); std::process::exit(1) })
}

fn resource_path(relative: &str) -> PathBuf {
    match runtime::resource(relative) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("resource lookup failed: {error:#}");
            std::process::exit(1);
        }
    }
}

fn output_path(relative: &str) -> PathBuf {
    match runtime::output_dir(relative) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("output directory setup failed: {error:#}");
            std::process::exit(1);
        }
    }
}

/// Parse `x,y,z` in scene space for `--center`.
fn parse_vec3(text: &str) -> Option<glam::Vec3> {
    let parts: Vec<f32> = text
        .split(',')
        .map(|part| part.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .ok()?;
    match parts.as_slice() {
        [x, y, z] => Some(glam::Vec3::new(*x, *y, *z)),
        _ => None,
    }
}

/// Parse `1400x800` for `STUDIO_WINDOW_SIZE`.
fn parse_window_size(text: &str) -> Option<Bounds<Pixels>> {
    let (width, height) = text.split_once('x')?;
    let width = width.trim().parse::<f32>().ok()?;
    let height = height.trim().parse::<f32>().ok()?;
    if width < 900.0 || height < 560.0 {
        return None;
    }
    Some(Bounds::new(point(px(0.), px(0.)), size(px(width), px(height))))
}

/// S3 摆骨用的定位器输入：眼球枢轴取 C3 校正后的球心，牙齿/舌头取部件顶点。
pub(crate) fn build_faceit_locators(loaded: &loader::LoadedCharacter) -> model_core::face::rig_fit::LocatorInputs {
    let mut locators = model_core::face::rig_fit::LocatorInputs::default();
    for pivot in &loaded.eye_pivots {
        match pivot.bone {
            model_core::config::BoneName::EyeL => locators.eye_pivot_l = Some(pivot.center),
            model_core::config::BoneName::EyeR => locators.eye_pivot_r = Some(pivot.center),
            _ => {}
        }
    }
    let vertices_of = |kind: model_core::face::PartKind| -> Option<Vec<glam::Vec3>> {
        let mut points = Vec::new();
        for classification in loaded.classifications.iter().filter(|item| item.kind == kind) {
            let Some(part) = loaded
                .parts
                .iter()
                .find(|part| part.node == classification.node && part.primitive == classification.primitive)
            else {
                continue;
            };
            for vertex in &loaded.vertices[part.vertex_start..part.vertex_start + part.vertex_count] {
                points.push(face_bones::glb_point_to_sha(glam::Vec3::from_array(vertex.position)));
            }
        }
        (!points.is_empty()).then_some(points)
    };
    locators.upper_teeth = vertices_of(model_core::face::PartKind::TeethUpper);
    locators.lower_teeth = vertices_of(model_core::face::PartKind::TeethLower);
    locators.tongue = vertices_of(model_core::face::PartKind::Tongue);
    locators
}

#[path = "binding_cli.rs"]
mod binding_cli;

fn face_output(model: &std::path::Path, suffix: &str) -> PathBuf {
    crate::regen::face_artifact(model, suffix).unwrap_or_else(|error| {
        eprintln!("无法定位工程数据：{error:#}");
        std::process::exit(1)
    })
}

pub(crate) fn run() {
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|s| s == "--input") {
        let result = args.get(i + 1).ok_or_else(|| anyhow::anyhow!("--input 需要 GLB 路径"))
            .and_then(|path| runtime::select_model(std::path::Path::new(path)));
        if let Err(error) = result { eprintln!("导入失败: {error:#}"); std::process::exit(1); }
        args.drain(i..=i + 1);
    }
    if let Some(i) = args.iter().position(|s| s == "--body-node") {
        let Some(index) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) else {
            eprintln!("--body-node 需要节点编号"); std::process::exit(1);
        };
        let _ = runtime::BODY_NODE_INDEX.set(index);
        args.drain(i..=i + 1);
    }
    match binding_cli::configure(&mut args) {
        Ok(true) => return,
        Ok(false) => {}
        Err(error) => { eprintln!("绑定失败: {error:#}"); std::process::exit(1); }
    }
    // Structural summary of a GLB/glTF file: what is really inside and
    // whether the viewport can load it. Answers "why is my export so
    // small" without loading the model.
    if let Some(i) = args.iter().position(|s| s == "--glb-info") {
        let path = args
            .get(i + 1)
            .filter(|value| !value.starts_with("--"))
            .map(PathBuf::from)
            .unwrap_or_else(selected_model);
        println!("{}", crate::glb_info::report(&path));
        return;
    }
    if let Some(i) = args.iter().position(|s| s == "--export-glb") {
        let result = args.get(i + 1).ok_or_else(|| anyhow::anyhow!("--export-glb 需要新文件路径"))
            .and_then(|out| model_core::export::export_glb(&selected_model(), std::path::Path::new(out)));
        match result {
            Ok(report) => println!("{report:#}"),
            Err(error) => { eprintln!("导出失败: {error:#}"); std::process::exit(1); }
        }
        return;
    }
    if args.iter().any(|s| s == "--rough-scan" || s == "--preflight") {
        let path = selected_model();
        let result = (|| -> anyhow::Result<()> {
            let loaded = loader::load_glb(&path)?;
            println!("主体 {}，顶点 {}，候选点 {}", loaded.parts.iter().find(|p| p.is_body).unwrap().node, loaded.body_mesh.positions.len(), loaded.landmarks.len());
            if args.iter().any(|s| s == "--rough-scan") {
                loader::save_body_landmarks(&path, &loaded)?;
                runtime::configure_mediapipe()?;
                let hands = runtime::resource("runtime/models/hand_landmarker.task")
                    .and_then(|task| hand_bake::run(&path, &task, None));
                let face = runtime::resource("runtime/models/face_landmarker.task")
                    .and_then(|task| face_annotate::annotate_face_with_hair(&path, &task, false))
                    .and_then(|anchors| faceit_landmarks::save(&path, &faceit_landmarks::map(&anchors.all)));
                if let Err(error) = &hands { eprintln!("手部粗标未完成: {error:#}"); }
                if let Err(error) = &face { eprintln!("面部粗标未完成: {error:#}"); }
                let reopened = loader::load_glb(&path)?;
                println!("重开草稿: {} 骨，{}", reopened.skeleton.bones.len(), reopened.hand_note);
                anyhow::ensure!(hands.is_ok() && face.is_ok(), "粗标部分完成，身体草稿已保存");
            }
            Ok(())
        })();
        if let Err(error) = result { eprintln!("{error:#}"); std::process::exit(1); }
        return;
    }

    // Headless face snapshot: render the head with the viewport's own WGPU
    // pipeline and write PNG + depth + camera matrix. No window needed.
    if args.iter().any(|arg| arg == "--list-parts") {
        let model_path = selected_model();
        if let Err(error) = face_shot::list_parts(&model_path) {
            eprintln!("list-parts failed: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    // S1: MediaPipe Pose 检测。离屏渲染全身正面图 → 人体检测 → 打印 33 点。
    // 视口里的自动识别走同一条链路（pose_detect::pipeline）。
    if args.iter().any(|arg| arg == "--detect-pose") {
        let model_path = selected_model();
        if let Err(error) = runtime::configure_mediapipe() {
            eprintln!("detect-pose failed: {error:#}");
            std::process::exit(1);
        }
        let options = pose_detect::shot::BodyShotOptions::default();
        match pose_detect::pipeline::detect_pose(&model_path, &options) {
            Ok((frame, detections, loaded)) => {
                print!("{}", pose_detect::pipeline::format_report(&detections, &frame, &loaded.coarse_regions));
            }
            Err(error) => {
                eprintln!("detect-pose failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    // 视口「自动识别」用的同一条链路，命令行可单独验证。
    if args.iter().any(|arg| arg == "--auto-detect") {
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
                if outcome.weak.is_empty() { "无".to_string() } else { outcome.weak.join("、") }
            ),
            Err(error) => {
                eprintln!("auto-detect failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|arg| arg == "--auto-detect-face") {
        let model_path = selected_model();
        if let Err(error) = runtime::configure_mediapipe() {
            eprintln!("auto-detect-face failed: {error:#}");
            std::process::exit(1);
        }
        match pose_detect::face::run_face_detection(&model_path, None, |stage| println!("· {stage}")) {
            Ok(message) => println!("面部识别完成 · {message}"),
            Err(error) => {
                eprintln!("auto-detect-face failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    // P2-3 face pose acceptance: one button per key, one screenshot each,
    // and an honest split between "the interface works" and "the generated
    // result is good enough".
    if args.iter().any(|arg| arg == "--face-pose") {
        let model_path = selected_model();
        let mut out_dir = output_path("assets/characters/face_probe_out/face_pose");
        let mut size = 1024_u32;
        let mut only: Option<String> = None;
        let mut cursor = args.iter().position(|arg| arg == "--face-pose").unwrap() + 1;
        while cursor < args.len() {
            let flag = args[cursor].as_str();
            let value = args.get(cursor + 1).cloned();
            match flag {
                "--out" => {
                    if let Some(path) = value {
                        out_dir = PathBuf::from(path);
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
        return;
    }
    // 标注叠加出图：把当前摆好的 FaceIt 骨网投影叠到人脸上，核对标注几何
    //（尤其是嘴角那一段是折角还是弧）。默认只框嘴部。
    if args.iter().any(|arg| arg == "--face-annotation") {
        let model_path = selected_model();
        let mut out = output_path("assets/characters/face_probe_out/annotation_overlay.png");
        let mut size = 1024_u32;
        let mut whole_head = false;
        let mut margin = 1.35_f32;
        let mut rig = false;
        let mut cursor = args.iter().position(|arg| arg == "--face-annotation").unwrap() + 1;
        while cursor < args.len() {
            match args[cursor].as_str() {
                "--out" => {
                    if let Some(path) = args.get(cursor + 1) {
                        out = PathBuf::from(path);
                    }
                    cursor += 2;
                }
                "--size" => {
                    if let Some(parsed) = args.get(cursor + 1).and_then(|text| text.parse::<u32>().ok()) {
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
                    if let Some(parsed) = args.get(cursor + 1).and_then(|text| text.parse::<f32>().ok()) {
                        margin = parsed;
                    }
                    cursor += 2;
                }
                _ => break,
            }
        }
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
        return;
    }
    // P2-5 S5 验收：形态键走 GPU 顶点阶段，出图 + 语义断言。
    // `--morph-pose [name ...]` 逐形出图（缺省全部 52 形）；`--morph-rest` 出一张
    // 零权重基线，用来和单形图做差，确认「没激活的形确实不动」。
    if args.iter().any(|arg| arg == "--morph-pose") {
        let model_path = selected_model();
        let mut out_dir = output_path("assets/characters/face_probe_out/morph");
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
                "--out" => { if let Some(path) = value { out_dir = PathBuf::from(path); } cursor += 2; }
                "--size" => { if let Some(parsed) = value.and_then(|t| t.parse::<u32>().ok()) { size = parsed; } cursor += 2; }
                "--weight" => { if let Some(parsed) = value.and_then(|t| t.parse::<f32>().ok()) { weight = parsed; } cursor += 2; }
                "--yaw" => { if let Some(parsed) = value.and_then(|t| t.parse::<f32>().ok()) { yaw = parsed; } cursor += 2; }
                "--pitch" => { if let Some(parsed) = value.and_then(|t| t.parse::<f32>().ok()) { pitch = parsed; } cursor += 2; }
                "--morph-rest" => { rest_only = true; cursor += 1; }
                other if !other.starts_with("--") => { wanted.push(other.to_string()); cursor += 1; }
                _ => break,
            }
        }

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
                Err(error) => { eprintln!("morph rest failed: {error:#}"); std::process::exit(1); }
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
                .filter_map(|shape| shape.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .collect(),
            None => {
                eprintln!("morph-pose failed: 读不到形态键 sidecar {}（先跑 --faceit-bake）", sidecar.display());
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
                Err(error) => { eprintln!("morph {name} failed: {error:#}"); std::process::exit(1); }
            }
        }
        return;
    }
    // P2-1 lip gap diagnostics: per-slice table of the anchor-walk rule, the
    // detected gap extent that acts as the temporary mouth-corner boundary, and
    // the internal-structure counters (same chain / boundary edges in the
    // window / arc length to the second fold).
    if args.iter().any(|arg| arg == "--lip-gap") {
        let model_path = selected_model();
        let loaded = match loader::load_glb(&model_path) {
            Ok(loaded) => loaded,
            Err(error) => {
                eprintln!("lip-gap failed: {error:#}");
                std::process::exit(1);
            }
        };
        match &loaded.mouth_sheet {
            Some(sheet) => {
                print!("{}", sheet.report());
                let (left, right) = sheet.gap_ends();
                println!(
                    "gap ends (temporary corner boundary): left=({:+.4},{:+.4},{:+.4}) right=({:+.4},{:+.4},{:+.4})",
                    left.x, left.y, left.z, right.x, right.y, right.z
                );
            }
            None => {
                eprintln!("lip-gap: no lip curves detected");
                std::process::exit(1);
            }
        }
        return;
    }
    // P2-0 part classification report: names the category each facial part
    // was assigned, the bone it was rigidly bound to, and the confidence.
    // Parts whose confidence is insufficient stay PENDING and keep the root
    // binding until a human confirms the category.
    // 口腔部件（上下牙、舌头）几何导出。
    //
    // 牙齿与舌头是**独立图元**，不在头壳里：形态键 CSR 只覆盖头壳区间，
    // 所以它们既拿不到嘴部形态，也拿不到 FaceIt 参考数据。这份导出把它们的
    // GPU 顶点区间与 SHA 空间静止几何交给两个下游：
    //
    // * FaceIt 参考脚本：建 faceit_upper_teeth / faceit_lower_teeth /
    //   faceit_tongue 顶点组，拿到牙舌的真实位移（不建顶点组时 FaceIt 会把
    //   对应骨整组删掉，参考侧就没有牙舌）。
    // * 运行时联动：下牙与舌头按颌骨刚体变换跟随嘴部形态键。
    if args.iter().any(|arg| arg == "--export-mouth-parts") {
        let model_path = selected_model();
        let loaded = match loader::load_glb(&model_path) {
            Ok(loaded) => loaded,
            Err(error) => {
                eprintln!("export-mouth-parts failed: {error:#}");
                std::process::exit(1);
            }
        };
        let parts = loader::mouth_parts(&loaded);
        let doc = serde_json::json!({
            "version": 1,
            "parts": parts
                .iter()
                .map(|part| serde_json::json!({
                    "kind": part.kind.label(),
                    "node": part.node,
                    "primitive": part.primitive,
                    "gpu_base": part.gpu_base,
                    "vertex_count": part.vertex_count,
                    "positions": part
                        .positions
                        .iter()
                        .map(|point| point.to_array())
                        .collect::<Vec<_>>(),
                    "triangles": part.triangles,
                }))
                .collect::<Vec<_>>(),
        });
        let out = match crate::project::data_path(
            &model_path,
            crate::project::Group::Morphs,
            crate::project::files::MOUTH_PARTS,
        ) {
            Ok(path) => path,
            Err(error) => {
                eprintln!("export-mouth-parts failed: {error:#}");
                std::process::exit(1);
            }
        };
        let bytes = match serde_json::to_vec(&doc) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("export-mouth-parts failed: {error:#}");
                std::process::exit(1);
            }
        };
        match crate::project::write_atomic(&out, &bytes) {
            Ok(()) => {
                for part in &parts {
                    println!(
                        "  {:<12} {} #{} {} vertices, gpu [{}..{})",
                        part.kind.label(),
                        part.node,
                        part.primitive,
                        part.vertex_count,
                        part.gpu_base,
                        part.end()
                    );
                }
                println!("wrote {}", out.display());
            }
            Err(error) => {
                eprintln!("export-mouth-parts failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|arg| arg == "--classify-parts") {
        let model_path = selected_model();
        let loaded = match loader::load_glb(&model_path) {
            Ok(loaded) => loaded,
            Err(error) => {
                eprintln!("classify-parts failed: {error:#}");
                std::process::exit(1);
            }
        };
        print!("{}", face::format_report(&loaded.classifications));
        println!("\nFACIAL BONES (SHA 1.1, derived from mesh)");
        for bone in &loaded.facial_bones {
            println!(
                "  {:<14} head=({:+.4},{:+.4},{:+.4}) tail=({:+.4},{:+.4},{:+.4})  {}",
                bone.name.as_str(),
                bone.head.x, bone.head.y, bone.head.z,
                bone.tail.x, bone.tail.y, bone.tail.z,
                bone.note
            );
        }
        print!("{}", face_bones::format_eye_pivots(&loaded.eye_pivots));
        return;
    }
    if args.iter().any(|arg| arg == "--annotate-face") {
        if let Err(error) = runtime::configure_mediapipe() {
            eprintln!("annotate-face failed: {error:#}");
            std::process::exit(1);
        }
        let model_path = selected_model();
        let landmark_model = resource_path("runtime/models/face_landmarker.task");
        match face_annotate::annotate_face(&model_path, &landmark_model) {
            Ok(anchors) => println!("{}", face_annotate::format_report(&anchors)),
            Err(error) => {
                eprintln!("annotate-face failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    // P2-5 S2：MediaPipe 478 点 → FaceIt 72 语义地标，写 GLB 旁 sidecar。
    // 这是路线 D（FaceIt 骨网烘焙）的地标输入；C 档点（额头/太阳穴/脸颊中部）
    // 由相邻点外推，是后期人工标注优先复核的对象。
    // 取景不带头发：刘海挡在额头皮肤前面，带发渲染时额头点会回投影到头发上。
    if args.iter().any(|arg| arg == "--faceit-landmarks") {
        if let Err(error) = runtime::configure_mediapipe() {
            eprintln!("faceit-landmarks failed: {error:#}");
            std::process::exit(1);
        }
        let model_path = selected_model();
        let landmark_model = resource_path("runtime/models/face_landmarker.task");
        let anchors = match face_annotate::annotate_face_with_hair(&model_path, &landmark_model, false) {
            Ok(anchors) => anchors,
            Err(error) => {
                eprintln!("faceit-landmarks failed: {error:#}");
                std::process::exit(1);
            }
        };
        let set = faceit_landmarks::map(&anchors.all);
        print!("{}", faceit_landmarks::format_report(&set));
        match faceit_landmarks::save(&model_path, &set) {
            Ok(path) => println!("wrote {}", path.display()),
            Err(error) => {
                eprintln!("faceit-landmarks failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    // P2-5 S3：按 sidecar 的 72 地标 + 部件几何定位器，把 FaceIt 骨网摆到模型头部。
    // 产物是 199 根骨的新位置（SHA 空间），90 根 DEF 骨是后续权重与烘焙的输入。
    if args.iter().any(|arg| arg == "--faceit-rig") {
        let model_path = selected_model();
        let loaded = match loader::load_glb(&model_path) {
            Ok(loaded) => loaded,
            Err(error) => {
                eprintln!("faceit-rig failed: {error:#}");
                std::process::exit(1);
            }
        };
        let points = match faceit_landmarks::load(&model_path) {
            Ok(Some(points)) => points,
            Ok(None) => {
                eprintln!("faceit-rig failed: 没有地标 sidecar，先跑 --faceit-landmarks");
                std::process::exit(1);
            }
            Err(error) => {
                eprintln!("faceit-rig failed: {error:#}");
                std::process::exit(1);
            }
        };
        let locators = build_faceit_locators(&loaded);
        match model_core::face::rig_fit::place(&points, &locators, &faceit_landmarks::mirror_pairs()) {
            Ok(rig) => {
                print!("{}", model_core::face::rig_fit::format_report(&rig));
                let out = face_output(&model_path, "rig");
                match serde_json::to_string_pretty(&rig) {
                    Ok(text) => match crate::project::write_atomic(&out, text.as_bytes()) {
                        Ok(()) => println!("wrote {}", out.display()),
                        Err(error) => {
                            eprintln!("faceit-rig failed: {error:#}");
                            std::process::exit(1);
                        }
                    },
                    Err(error) => {
                        eprintln!("faceit-rig failed: {error:#}");
                        std::process::exit(1);
                    }
                }
            }
            Err(error) => {
                eprintln!("faceit-rig failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    // P2-5 S3 后半：在焊接后的头壳上求 FaceIt 90 根 DEF 骨的权重。
    // 只服务离线烘焙（S4），不覆盖运行时 SHA 60 骨的蒙皮权重。
    // P2-5 S4：逐形烘焙稀疏 BlendShape delta（先跑 12 形子集验证全链）。
    // 输入：重锚定姿态表 + 权重 sidecar + 头壳顶点；产物 <stem>_faceit_morphs.json。
    if let Some(i) = args.iter().position(|arg| arg == "--eight-shell") {
        let result = args.get(i + 1).ok_or_else(|| anyhow::anyhow!("缺少头壳输出目录"))
            .and_then(|dir| generate::export_shell(&selected_model(), std::path::Path::new(dir)));
        if let Err(e) = result {
            eprintln!("头壳导出失败 {e:#}");
            std::process::exit(1);
        }
        return;
    }
    if args.iter().any(|arg| arg == "--faceit-bake") {
        if let Err(e)=generate::run(&selected_model(),!args.iter().any(|v|v=="--reset-lids"),None,|msg|println!("{msg}")){eprintln!("faceit-bake failed: {e:#}");std::process::exit(1);}
        return;
    }

    // P2-5 S4 前置：把 FaceIt 姿态表逐骨重锚定到摆骨后的新骨架。
    // 输入：assets/faceit/faceit_def_pose.json + faceit_rig.json + 本模型的摆骨结果。
    // 产物：<stem>_faceit_pose_reanchored.json（52 形 × 90 骨，已在新骨架标架下）。
    if args.iter().any(|arg| arg == "--faceit-reanchor") {
        use model_core::face::pose_bake::{PoseTable, ReanchorContext};

        let model_path = selected_model();
        let loaded = match loader::load_glb(&model_path) {
            Ok(loaded) => loaded,
            Err(error) => {
                eprintln!("faceit-reanchor failed: {error:#}");
                std::process::exit(1);
            }
        };
        let points = match faceit_landmarks::load(&model_path) {
            Ok(Some(points)) => points,
            Ok(None) => {
                eprintln!("faceit-reanchor failed: 没有地标 sidecar，先跑 --faceit-landmarks");
                std::process::exit(1);
            }
            Err(error) => {
                eprintln!("faceit-reanchor failed: {error:#}");
                std::process::exit(1);
            }
        };
        let locators = build_faceit_locators(&loaded);
        let rig = match model_core::face::rig_fit::place(&points, &locators, &faceit_landmarks::mirror_pairs()) {
            Ok(rig) => rig,
            Err(error) => {
                eprintln!("faceit-reanchor failed: 摆骨失败 {error:#}");
                std::process::exit(1);
            }
        };

        let pose_path = resource_path("assets/faceit/faceit_def_pose.json");
        let table = match PoseTable::load(&pose_path) {
            Ok(table) => table,
            Err(error) => {
                eprintln!("faceit-reanchor failed: {error:#}");
                std::process::exit(1);
            }
        };
        let ref_path = resource_path("assets/faceit/faceit_rig.json");
        let ref_text = match std::fs::read_to_string(&ref_path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("faceit-reanchor failed: 读取 {}: {error:#}", ref_path.display());
                std::process::exit(1);
            }
        };
        let reference: serde_json::Value = match serde_json::from_str(&ref_text) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("faceit-reanchor failed: 解析 {}: {error:#}", ref_path.display());
                std::process::exit(1);
            }
        };
        let ctx = match ReanchorContext::new(&reference, &rig, &rig.similarity) {
            Ok(ctx) => ctx,
            Err(error) => {
                eprintln!("faceit-reanchor failed: {error:#}");
                std::process::exit(1);
            }
        };
        match ctx.reanchor_table(&table) {
            Ok(reanchored) => {
                // 数据层保持 FaceIt 原始完整语义：mouthClose = 张口 + 嘴唇闭合，
                // 不替调用方减 jawOpen。是否并用由调用方决定（见 §10 拍板更新）。
                // ExpressionPose.subtract 机制保留为通用能力，但此处不再写死。
                let moved = reanchored.expressions.iter().map(|e| {
                    e.bones.values().filter(|d| !d.is_identity()).count()
                }).sum::<usize>();
                println!(
                    "reanchor: {} 形 × {} 骨, 全局 scale={:.4}, 非零 delta {} 条",
                    reanchored.expressions.len(),
                    reanchored.deform_bones.len(),
                    ctx.scale(),
                    moved
                );
                let out = face_output(&model_path, "pose_reanchored");
                match serde_json::to_string_pretty(&reanchored) {
                    Ok(text) => match crate::project::write_atomic(&out, text.as_bytes()) {
                        Ok(()) => println!("wrote {}", out.display()),
                        Err(error) => {
                            eprintln!("faceit-reanchor failed: {error:#}");
                            std::process::exit(1);
                        }
                    },
                    Err(error) => {
                        eprintln!("faceit-reanchor failed: {error:#}");
                        std::process::exit(1);
                    }
                }
            }
            Err(error) => {
                eprintln!("faceit-reanchor failed: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }

    if args.iter().any(|arg| arg == "--faceit-weights") {
        let model_path = selected_model();
        let loaded = match loader::load_glb(&model_path) {
            Ok(loaded) => loaded,
            Err(error) => {
                eprintln!("faceit-weights failed: {error:#}");
                std::process::exit(1);
            }
        };
        let points = match faceit_landmarks::load(&model_path) {
            Ok(Some(points)) => points,
            Ok(None) => {
                eprintln!("faceit-weights failed: 没有地标 sidecar，先跑 --faceit-landmarks");
                std::process::exit(1);
            }
            Err(error) => {
                eprintln!("faceit-weights failed: {error:#}");
                std::process::exit(1);
            }
        };
        let Some(shell) = loader::welded_head_shell(&loaded) else {
            eprintln!("faceit-weights failed: 找不到头壳部件");
            std::process::exit(1);
        };
        let locators = build_faceit_locators(&loaded);
        let rig = match model_core::face::rig_fit::place(&points, &locators, &faceit_landmarks::mirror_pairs()) {
            Ok(rig) => rig,
            Err(error) => {
                eprintln!("faceit-weights failed: 摆骨失败 {error:#}");
                std::process::exit(1);
            }
        };
        // 没有下牙就没有 front_limit：规则 2 整体跳过（与运行时口径一致）。
        let front_limit = loader::face_front_limit_y(&loaded).unwrap_or(f32::NEG_INFINITY);
        let inputs = model_core::face::faceit_weights::WeightInputs {
            rig: &rig,
            positions: &shell.mesh.positions,
            triangles: &shell.mesh.triangles,
            mouth_sheet: if front_limit.is_finite() { loaded.mouth_sheet.as_ref() } else { None },
            label_index: None,
            front_limit,
        };
        match model_core::face::faceit_weights::solve(&inputs) {
            Ok(weights) => {
                print!(
                    "{}",
                    model_core::face::faceit_weights::format_report(&weights, &shell.mesh.positions, &rig)
                );
                let out = face_output(&model_path, "weights");
                match serde_json::to_string(&weights) {
                    Ok(text) => match crate::project::write_atomic(&out, text.as_bytes()) {
                        Ok(()) => println!("wrote {}", out.display()),
                        Err(error) => {
                            eprintln!("faceit-weights failed: {error:#}");
                            std::process::exit(1);
                        }
                    },
                    Err(error) => {
                        eprintln!("faceit-weights failed: {error:#}");
                        std::process::exit(1);
                    }
                }
            }
            Err(error) => {
                eprintln!("faceit-weights failed: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    // P2-7 hand-landmarker FFI probe: run the bundled libmediapipe.dll hand
    // landmarker on one rendered hand image and print the 21 landmarks as
    // JSON. This is the consistency gate that pins the hand FFI ABI to the
    // pip mediapipe results before any bone work builds on it.
    if let Some(index) = args.iter().position(|arg| arg == "--hand-probe") {
        let mut image_path: Option<PathBuf> = None;
        let mut model_path = resource_path("runtime/models/hand_landmarker.task");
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
                        model_path = PathBuf::from(path);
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
        return;
    }
    // P2-7 手部关节烘焙：渲染两只手的掌侧图 → MediaPipe 21 点 → 深度回投影 →
    // 写 <模型名>_hand_joints.json。`--show-hands` 只读缓存、不渲染。
    if args.iter().any(|arg| arg == "--bake-hands") || args.iter().any(|arg| arg == "--show-hands") {
        let print_only = args.iter().any(|arg| arg == "--show-hands");
        let mut model_path = selected_model();
        let mut task_path = resource_path("runtime/models/hand_landmarker.task");
        let mut out_dir: Option<PathBuf> = Some(output_path("assets/characters/hand_probe_out/bake"));
        let mut cursor = 1;
        while cursor < args.len() {
            let flag = args[cursor].as_str();
            let value = args.get(cursor + 1).cloned();
            match flag {
                "--model" => {
                    if let Some(path) = value {
                        model_path = PathBuf::from(path);
                    }
                    cursor += 2;
                }
                "--task" => {
                    if let Some(path) = value {
                        task_path = PathBuf::from(path);
                    }
                    cursor += 2;
                }
                "--out" => {
                    out_dir = value.map(PathBuf::from);
                    cursor += 2;
                }
                _ => cursor += 1,
            }
        }
        let outcome = if print_only {
            hand_bake::print_sidecar(&model_path)
        } else {
            hand_bake::run(&model_path, &task_path, out_dir)
        };
        if let Err(error) = outcome {
            eprintln!("hand bake failed: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    // P2-7 出图验收：两只手 × 张开/握拳/点指/对掌，各一张图。
    // 姿态与探针判定同源（`pose::finger_pose`），图里看到的弯折就是探针量到的。
    //
    // 默认机位是**掌侧**（pitch −90，从手下方往上看）：这只手的掌心朝 −Z，
    // pitch +90 拍到的是手背——对掌时拇指整根躲到手掌后面，图里根本看不到，
    // 等于最关键的那个姿态没有视觉验收。`--pitch 90` 可以改回背侧。
    if args.iter().any(|arg| arg == "--finger-pose") {
        let model_path = selected_model();
        let mut out_dir = output_path("assets/characters/hand_probe_out/finger_pose");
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
                        out_dir = PathBuf::from(path);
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
                    include: loaded.parts.iter().filter(|part| part.is_body).take(1).map(|part| part.node.clone()).collect(),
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
                    Ok(()) => println!("{side} {} ({}) -> {}", kind.name(), kind.label(), out_png.display()),
                    Err(error) => {
                        eprintln!("finger pose {side}/{} failed: {error:#}", kind.name());
                        std::process::exit(1);
                    }
                }
            }
        }
        return;
    }
    // 排查入口：把某个手指姿态下的拉伸三角形列出来（定位薄楔/拉丝）。
    if args.iter().any(|arg| arg == "--stretch") {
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
        return;
    }
    if let Some(index) = args.iter().position(|arg| arg == "--face-shot") {
        let model_path = selected_model();
        let mut options = FaceShotOptions::default();
        let mut cursor = index + 1;
        if let Some(next) = args.get(cursor) {
            if !next.starts_with("--") {
                options.out_png = PathBuf::from(next);
                cursor += 1;
            }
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
        if let Err(error) = face_shot::run(&model_path, &options) {
            eprintln!("face shot failed: {error:#}");
            std::process::exit(1);
        }
        return;
    }

    // Headless P1-1 + P1-2 acceptance run: build the draft skeleton and the
    // simplified weights from the GLB, run all structure/region checks, and
    // exit with a status code. This is the repeatable regression entry point.
    if std::env::args().any(|arg| arg == "--check") {
        let model_path = selected_model();
        let reference_path = resource_path("assets/characters/nren-12_p1_rig_v1_sha_axes.json");
        match pipeline::run_headless_checks(&model_path, &reference_path) {
            Ok((rig_passed, skin_passed, probe_passed, pending_passed)) => {
                if !rig_passed {
                    eprintln!("draft rig structure checks FAILED");
                }
                if !skin_passed {
                    eprintln!("skin weight checks FAILED");
                }
                if !probe_passed {
                    eprintln!("pose probe checks FAILED");
                }
                if !pending_passed {
                    eprintln!(
                        "unconfirmed parts FAILED: confirm the category, or register the part \
                         in face::parts::ACCEPTED_PENDING_PARTS if it is a known deferred gap"
                    );
                }
                if !rig_passed || !skin_passed || !probe_passed || !pending_passed {
                    std::process::exit(1);
                }
            }
            Err(error) => {
                eprintln!("pipeline check failed: {error}");
                std::process::exit(1);
            }
        }
        return;
    }

    // Keep headless checks on their reference model and respect explicit --input.
    if !args.iter().any(|arg| arg == "--input") {
        let path = resource_path("assets/characters/role-1_export.glb");
        if let Err(error) = runtime::select_model(&path) {
            eprintln!("无法打开默认模型 {}：{error:#}", path.display());
            std::process::exit(1);
        }
    }

    // AllAssets carries the full Lucide catalog (including lock-keyhole for
    // the topbar fixed-view toggle); the curated default bundle omits it.
    application().with_assets(assets::AllAssets).run(|cx| {
        init(cx);
        // Studio is a dark workspace; `init` defaults to Light. See the frozen
        // style contract in ../../规范/UI-样式规范-gpui-kit-1.0.md.
        Theme::change(ThemeMode::Dark, None, cx);
        // Align the component theme tokens with the studio palette from the
        // topbar design draft, so inputs, sliders and popups inherit the same
        // blue-gray surfaces and accent as the hand-built chrome.
        Theme::update(cx, |theme| {
            let fg = palette::fg();
            let accent = palette::accent();
            theme.colors.background = palette::bg();
            theme.colors.foreground = fg;
            theme.colors.border = palette::border();
            theme.colors.input = palette::input();
            theme.colors.muted = palette::panel();
            theme.colors.muted_foreground = palette::muted();
            theme.colors.accent = accent;
            theme.colors.accent_foreground = palette::accent_fg();
            theme.colors.primary = accent;
            theme.colors.primary_foreground = palette::accent_fg();
            theme.colors.primary_hover = rgb(0x6aa0f9).into();
            theme.colors.primary_active = rgb(0x3f7fe8).into();
            theme.colors.secondary = palette::control();
            theme.colors.secondary_foreground = fg;
            theme.colors.secondary_hover = rgb(0x424651).into();
            theme.colors.secondary_active = rgb(0x2f333c).into();
            theme.colors.popover = palette::card();
            theme.colors.popover_foreground = fg;
            theme.colors.list_hover = palette::hover();
            theme.colors.list_active = accent.alpha(0.22);
            theme.colors.list_active_border = accent;
            theme.colors.tab_foreground = palette::muted();
            theme.colors.tab_active_foreground = fg;
            theme.colors.success = palette::success();
            theme.colors.success_foreground = palette::success();
            theme.colors.warning = palette::warning();
            theme.colors.warning_foreground = palette::warning();
            theme.colors.danger = palette::danger();
            theme.colors.danger_foreground = palette::danger();
            theme.colors.ring = accent;
            theme.colors.selection = accent.alpha(0.3);
            theme.colors.scrollbar = palette::hover();
            theme.colors.scrollbar_thumb = hsla(0.0, 0.0, 1.0, 0.15);
            theme.colors.scrollbar_thumb_hover = hsla(0.0, 0.0, 1.0, 0.25);
        });
        let mut options = WindowOptions::default();
        options.window_min_size = Some(size(px(900.), px(560.)));
        // `STUDIO_WINDOW_SIZE=1400x800` opens at an explicit size. Used for
        // screenshot verification on displays narrower than the default window,
        // where the inspector would otherwise start off-screen.
        if let Some(bounds) = std::env::var_os("STUDIO_WINDOW_SIZE")
            .and_then(|value| value.to_str().and_then(parse_window_size))
        {
            options.window_bounds = Some(WindowBounds::Windowed(bounds));
        }
        options.titlebar = Some(TitlebarOptions {
            title: Some("Model Bones Studio — Viewport Check".into()),
            ..Default::default()
        });
        open_window(options, cx, |window, cx| {
            cx.new(|cx| StudioPrototype::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}

#[path="generate.rs"]
pub(crate) mod generate;
