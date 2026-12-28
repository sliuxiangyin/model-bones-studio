use super::*;

pub(super) fn dispatch(args: &[String]) -> bool {
    if args.iter().any(|arg| arg == "--faceit-landmarks") {
        landmarks_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--faceit-rig") {
        rig_command();
        return true;
    }
    if let Some(i) = args.iter().position(|arg| arg == "--eight-shell") {
        export_shell_command(args, i);
        return true;
    }
    if args.iter().any(|arg| arg == "--faceit-bake") {
        bake_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--faceit-reanchor") {
        reanchor_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--faceit-weights") {
        weights_command();
        return true;
    }
    false
}

// P2-5 S2：MediaPipe 478 点 → FaceIt 72 语义地标，写 GLB 旁 sidecar。
// 这是路线 D（FaceIt 骨网烘焙）的地标输入；C 档点（额头/太阳穴/脸颊中部）
// 由相邻点外推，是后期人工标注优先复核的对象。
// 取景不带头发：刘海挡在额头皮肤前面，带发渲染时额头点会回投影到头发上。
fn landmarks_command() {
    if let Err(error) = runtime::configure_mediapipe() {
        eprintln!("faceit-landmarks failed: {error:#}");
        std::process::exit(1);
    }
    let model_path = selected_model();
    let landmark_model = resource_path("runtime/models/face_landmarker.task");
    let anchors = match face_annotate::annotate_face_with_hair(&model_path, &landmark_model, false)
    {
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
}

// P2-5 S3：按 sidecar 的 72 地标 + 部件几何定位器，把 FaceIt 骨网摆到模型头部。
// 产物是 199 根骨的新位置（SHA 空间），90 根 DEF 骨是后续权重与烘焙的输入。
fn rig_command() {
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
}

// P2-5 S3 后半：在焊接后的头壳上求 FaceIt 90 根 DEF 骨的权重。
// 只服务离线烘焙（S4），不覆盖运行时 SHA 60 骨的蒙皮权重。
// P2-5 S4：逐形烘焙稀疏 BlendShape delta（先跑 12 形子集验证全链）。
// 输入：重锚定姿态表 + 权重 sidecar + 头壳顶点；产物 <stem>_faceit_morphs.json。
fn export_shell_command(args: &[String], i: usize) {
    let result = args
        .get(i + 1)
        .ok_or_else(|| anyhow::anyhow!("缺少头壳输出目录"))
        .and_then(|dir| generate::export_shell(&selected_model(), std::path::Path::new(dir)));
    if let Err(e) = result {
        eprintln!("头壳导出失败 {e:#}");
        std::process::exit(1);
    }
}

fn bake_command() {
    eprintln!("固定 52 键生成已移除，请在形态键页勾选表情集后生成");
    std::process::exit(2);
}

// P2-5 S4 前置：把 FaceIt 姿态表逐骨重锚定到摆骨后的新骨架。
// 输入：assets/faceit/faceit_def_pose.json + faceit_rig.json + 本模型的摆骨结果。
// 产物：<stem>_faceit_pose_reanchored.json（52 形 × 90 骨，已在新骨架标架下）。
fn reanchor_command() {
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
    let rig = match model_core::face::rig_fit::place(
        &points,
        &locators,
        &faceit_landmarks::mirror_pairs(),
    ) {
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
            eprintln!(
                "faceit-reanchor failed: 读取 {}: {error:#}",
                ref_path.display()
            );
            std::process::exit(1);
        }
    };
    let reference: serde_json::Value = match serde_json::from_str(&ref_text) {
        Ok(value) => value,
        Err(error) => {
            eprintln!(
                "faceit-reanchor failed: 解析 {}: {error:#}",
                ref_path.display()
            );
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
            let moved = reanchored
                .expressions
                .iter()
                .map(|e| e.bones.values().filter(|d| !d.is_identity()).count())
                .sum::<usize>();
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
}

fn weights_command() {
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
    let rig = match model_core::face::rig_fit::place(
        &points,
        &locators,
        &faceit_landmarks::mirror_pairs(),
    ) {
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
        mouth_sheet: if front_limit.is_finite() {
            loaded.mouth_sheet.as_ref()
        } else {
            None
        },
        label_index: None,
        front_limit,
    };
    match model_core::face::faceit_weights::solve(&inputs) {
        Ok(weights) => {
            print!(
                "{}",
                model_core::face::faceit_weights::format_report(
                    &weights,
                    &shell.mesh.positions,
                    &rig
                )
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
}
