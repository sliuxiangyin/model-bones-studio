use super::*;

pub(super) fn dispatch(args: &[String]) -> bool {
    if args.iter().any(|arg| arg == "--lip-gap") {
        lip_gap_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--export-mouth-parts") {
        mouth_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--classify-parts") {
        classify_command();
        return true;
    }
    if args.iter().any(|arg| arg == "--annotate-face") {
        annotate_face_command();
        return true;
    }
    false
}

// P2-1 lip gap diagnostics: per-slice table of the anchor-walk rule, the
// detected gap extent that acts as the temporary mouth-corner boundary, and
// the internal-structure counters (same chain / boundary edges in the
// window / arc length to the second fold).
fn lip_gap_command() {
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
fn mouth_command() {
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
}

fn classify_command() {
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
            bone.head.x,
            bone.head.y,
            bone.head.z,
            bone.tail.x,
            bone.tail.y,
            bone.tail.z,
            bone.note
        );
    }
    print!("{}", face_bones::format_eye_pivots(&loaded.eye_pivots));
}

fn annotate_face_command() {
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
}
