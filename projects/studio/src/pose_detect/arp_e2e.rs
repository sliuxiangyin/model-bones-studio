//! `--arp-e2e`：干净工作目录里的离屏端到端验收链路。
//!
//! GLB 导入 → MediaPipe 身体/面部/手部自动检测 → 写回标注与手部侧车 →
//! 标记 → 网格自动检测 → 参考骨/变形骨（可选 dump）→ 蒙皮预览报告 → GLB 导出 +
//! 回读权重统计。全程只创建一个离屏 `GpuRenderer`；不依赖 Blender/Python/ARP。
//! 各阶段与 `--auto-detect`、`--auto-detect-face`、`--export-glb` 同源。

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use glam::Vec3;

use model_core::arp::body_source::{self, prepare_body, prepare_from_pose};
use model_core::hand_bones::HandJointSet;

use super::arp_e2e_report::{self, FinishInput};
use super::auto::{arp_chin, arp_input, center_detected, STAGES};
use super::detect::PoseLandmarker;
use super::pipeline;
use super::sanity::{self, Verdict};
use super::shot::{BodyShotOptions, render_body_frame_with};
use super::{
    arp_rig::{build_from_manual_markers, ArpRigDetailed, ArpRigOptions, ArpRigSettings},
    arp_rig_dump, arp_rig_media,
};

fn next_value<'a>(args: &'a [String], index: usize, flag: &str) -> Result<(&'a str, usize)> {
    let value = args
        .get(index + 1)
        .filter(|text| !text.starts_with("--"))
        .with_context(|| format!("{flag} 需要一个参数值"))?;
    Ok((value.as_str(), index + 2))
}

struct Args {
    model: Option<PathBuf>,
    out: PathBuf,
    report: Option<PathBuf>,
    dump: Option<PathBuf>,
}

fn parse_args(args: &[String]) -> Result<Args> {
    let mut model = None;
    let mut out = None;
    let mut report = None;
    let mut dump = None;
    let mut index = 0;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--arp-e2e" => index += 1,
            "--model" => {
                let (text, next) = next_value(args, index, flag)?;
                model = Some(PathBuf::from(text));
                index = next;
            }
            "--out" => {
                let (text, next) = next_value(args, index, flag)?;
                out = Some(PathBuf::from(text));
                index = next;
            }
            "--report" => {
                let (text, next) = next_value(args, index, flag)?;
                report = Some(PathBuf::from(text));
                index = next;
            }
            "--dump" => {
                let (text, next) = next_value(args, index, flag)?;
                dump = Some(PathBuf::from(text));
                index = next;
            }
            other if other.starts_with("--") => {
                bail!("未知的 --arp-e2e 选项：{other}（支持 --input/--model/--out/--report/--dump）")
            }
            _ => index += 1,
        }
    }
    let out = out.context("--arp-e2e 需要 --out <新 GLB 路径>")?;
    Ok(Args {
        model,
        out,
        report,
        dump,
    })
}

/// 命令行入口：解析参数并跑完整链路。
pub fn run(args: &[String]) -> Result<()> {
    let args = parse_args(args)?;
    let model = match &args.model {
        Some(path) => path.clone(),
        None => crate::runtime::model_path()
            .context("未选择模型：用 --input <glb> 或 --model <glb> 指定")?,
    };
    let model = model
        .canonicalize()
        .with_context(|| format!("模型不存在：{}", model.display()))?;
    if let Some(parent) = args.out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("创建输出目录 {}", parent.display()))?;
    }
    let summary = run_flow(&model, &args)?;
    println!(
        "E2E 完成 · 变形骨 {} 根 · 手动标记 {} · 自动标记 {} · 身体顶点 {} · 导出 {} 字节",
        summary.arp_bones,
        summary.manual_markers,
        summary.auto_markers,
        summary.body_vertices,
        summary.file_bytes
    );
    Ok(())
}

struct Summary {
    arp_bones: usize,
    manual_markers: usize,
    auto_markers: usize,
    body_vertices: usize,
    file_bytes: u64,
}

fn run_flow(model: &Path, args: &Args) -> Result<Summary> {
    let options = BodyShotOptions::default();
    let size = options.width;
    // 1. 单渲染器导入：后面身体取景、面部地标、手部特写都复用它。
    let mut renderer =
        pollster::block_on(crate::render::backend::GpuRenderer::new_with_size(
            model, size, size,
        ))
        .context("创建离屏渲染器失败")?;
    let loaded0 = crate::loader::load_glb(model)?;
    // 2. 全身取景 + MediaPipe Pose。
    println!("· {}", STAGES[0]);
    let frame = render_body_frame_with(&mut renderer, &loaded0, &options)?;
    let pose_model = crate::runtime::resource("runtime/models/pose_landmarker_lite.task")?;
    let detection = {
        let mut landmarker = PoseLandmarker::new(&pose_model)?;
        let detections = landmarker.detect(options.width, options.height, &frame.color)?;
        detections.into_iter().next().context(
            "没有检测到人体：确认模型是人体、朝向相机，或改用标注抽屉手动放置",
        )?
    };
    // 3. 候选回投影 + 低可见度点平滑 + 合理性校验。
    println!("· {}", STAGES[1]);
    let mut candidates = pipeline::checked_candidates(&frame, &detection, &loaded0.coarse_regions);
    for i in 0..candidates.len() {
        let point = &candidates[i];
        if point.confidence >= super::candidates::MIN_VISIBILITY
            || loaded0
                .landmarks
                .iter()
                .any(|p| p.id == point.id && p.edited)
        {
            continue;
        }
        let original = point.position;
        if let Some(hint) =
            loaded0
                .coarse_regions
                .joint_hint(&loaded0.body_mesh.positions, point.id, original)
        {
            candidates[i].position = hint;
            if !matches!(sanity::check(&candidates), Verdict::Ok) {
                candidates[i].position = original;
            }
        }
    }
    println!("· {}", STAGES[2]);
    if let Verdict::Rejected(problems) = sanity::check(&candidates) {
        bail!("检测结果不可信：{}", problems.join("；"));
    }
    println!("· {}", STAGES[3]);
    let weak: Vec<String> = sanity::weak_points(&candidates)
        .iter()
        .map(|id| (*id).to_string())
        .collect();
    // 4. 与视口自动识别同一口径的中间 ARP 校验（此时手部侧车尚未生成）。
    println!("· {}", STAGES[4]);
    let (sidecar_hands, sidecar_notes) =
        arp_rig_media::load_hands(model, &loaded0, &frame, &detection, false, &mut |_| {});
    let chin = arp_chin(model, &loaded0);
    let input0 = arp_input(&candidates, sidecar_hands, chin);
    let prep0 = prepare_from_pose(
        &input0,
        &loaded0.body_mesh.positions,
        &loaded0.body_mesh.triangles,
    )?;
    if !prep0.missing.is_empty() {
        bail!("ARP 骨架缺少导出必需骨：{}", prep0.missing.join("、"));
    }
    // 5. 写回身体标注（center_detected + merge，与自动识别保存一致）。
    println!("· {}", STAGES[5]);
    let detected: Vec<crate::loader::DetectedBodyPoint> = candidates
        .iter()
        .map(|candidate| crate::loader::DetectedBodyPoint {
            id: candidate.id.to_string(),
            position: candidate.position,
            confidence: candidate.confidence,
            source: "mediapipe_pose".into(),
        })
        .collect();
    let mut detected = detected;
    let loaded_now = crate::loader::load_glb(model)?;
    let signature_hex =
        crate::loader::body_annotation_signature(&loaded_now.body_mesh.positions);
    center_detected(&loaded_now, &mut detected);
    let merge = crate::loader::merge_body_detection(
        model,
        &signature_hex,
        &loaded_now.landmarks,
        &detected,
    )?;
    // 6. 面部地标（FaceIt 下巴锚点 + 回填 jaw/eye）。
    let face_note = super::face::run_face_detection_with_renderer(model, &mut renderer, |stage| {
        println!("· {stage}");
    })?;
    // 7. 手部特写 21 点，复用同一渲染器并用 Pose 锚点定位；成功后写手部侧车。
    let loaded_before_hands = crate::loader::load_glb(model)?;
    let signature = crate::hand_bones::vertex_signature(&loaded_before_hands.body_mesh.positions);
    let anchors = crate::hand::bake::placements(&frame, &detection);
    println!("· 手指 · 手背取景与关节检测");
    let (hand_results, renderer, _loaded_after) = crate::hand::capture::automatic_with_renderer(
        model,
        renderer,
        loaded_before_hands,
        [true, true],
        Some(anchors),
    );
    drop(_loaded_after);
    let (hand_notes, hand_failed) = save_hands(model, signature, hand_results)?;
    drop(renderer);
    finish(model, args, FinishInput {
        merge_updated: merge.updated,
        merge_kept: merge.kept_manual,
        landmarks: detection.landmarks.len(),
        weak,
        sidecar_notes,
        face_note,
        hand_notes,
        hand_failed,
        preview_bones: prep0.deform_bones,
    })
}

fn save_hands(
    model: &Path,
    signature: u64,
    results: [Result<[Vec3; 21]>; 2],
) -> Result<(Vec<String>, usize)> {
    let mut set: HandJointSet = crate::hand_bones::load_sidecar(model, signature)
        .0
        .unwrap_or_default();
    let mut notes = Vec::new();
    let mut failed = 0usize;
    for (index, result) in results.into_iter().enumerate() {
        let side = ["左手", "右手"][index];
        match result {
            Ok(points) => {
                let slot = if index == 0 {
                    &mut set.left
                } else {
                    &mut set.right
                };
                *slot = Some(crate::hand_bones::HandPoints { points });
                notes.push(format!("{side}特写检测成功"));
            }
            Err(error) => {
                failed += 1;
                notes.push(format!("{side}特写检测失败：{error:#}"));
            }
        }
    }
    if set.left.is_some() || set.right.is_some() {
        set.source = "mediapipe".into();
        crate::hand_bones::save_sidecar(model, signature, &set, vec![])?;
    }
    Ok((notes, failed))
}

fn finish(model: &Path, args: &Args, input: FinishInput) -> Result<Summary> {
    // 8. 重读全部侧车 → 生产预览/骨架校验报告。
    let loaded = crate::loader::load_glb(model)?;
    let preparation = prepare_body(model, &loaded).context("ARP 预览/骨架校验失败")?;
    let (rig_report, skin_report) = arp_e2e_report::preview_texts(&preparation);
    println!("{rig_report}");
    println!("{skin_report}");
    // 9. 与导出一致的标记输入 → 自动检测 → 参考骨/变形骨（可写 dump 供原版对照）。
    let pose_input = body_source::export_pose_input(model, &loaded);
    let manual_markers = body_source::export_manual_markers(model, &loaded);
    let fingers = pose_input.hands.iter().all(Option::is_some);
    let settings = ArpRigSettings {
        fingers_enable: fingers,
        fingers_to_detect: if fingers { 5 } else { 0 },
        ..ArpRigSettings::default()
    };
    let flat: Vec<u32> = loaded
        .body_mesh
        .triangles
        .iter()
        .flatten()
        .copied()
        .collect();
    let mut outcome =
        build_from_manual_markers(&manual_markers, &loaded.body_mesh.positions, &flat, &settings)?;
    outcome.weak = input.weak.clone();
    outcome.hand_notes = input.hand_notes.clone();
    let detailed = ArpRigDetailed {
        outcome,
        input: pose_input,
        vertices: loaded.body_mesh.positions.clone(),
        triangles: loaded.body_mesh.triangles.clone(),
    };
    if let Some(path) = &args.dump {
        let dump_options = ArpRigOptions {
            shot: BodyShotOptions::default(),
            settings: settings.clone(),
            detect_hands: true,
        };
        arp_rig_dump::write_dump(path, model, &dump_options, &detailed)?;
    }
    let arp_bones = detailed.outcome.rig.len();
    let manual_markers = detailed.outcome.manual_markers.len();
    let auto_markers = detailed.outcome.auto_markers.len();
    // 10. GLB 导出 + 回读权重统计。
    let export_report = model_core::export::export_glb(model, &args.out)?;
    let glb = arp_e2e_report::glb_stats(&args.out, &detailed, &loaded)?;
    let checks = arp_e2e_report::build_checks(
        &input,
        fingers,
        &preparation,
        arp_bones,
        &export_report,
        &glb,
    );
    let report = arp_e2e_report::build_report(
        model,
        &args.out,
        args.dump.as_deref(),
        &input,
        fingers,
        &preparation,
        (&rig_report, &skin_report),
        (manual_markers, auto_markers, arp_bones),
        &settings,
        &export_report,
        &glb,
        &checks,
    );
    if let Some(path) = &args.report {
        arp_e2e_report::write_json(path, &report)?;
    }
    println!("{export_report:#}");
    println!("E2E 检查：{checks}");
    let failed: Vec<String> = checks
        .as_object()
        .map(|map| {
            map.iter()
                .filter(|(_, value)| value.as_bool() == Some(false))
                .map(|(key, _)| key.clone())
                .collect()
        })
        .unwrap_or_default();
    if !failed.is_empty() {
        bail!("端到端验收检查失败：{}", failed.join("、"));
    }
    Ok(Summary {
        arp_bones,
        manual_markers,
        auto_markers,
        body_vertices: glb["body"]["vertices"].as_u64().unwrap_or(0) as usize,
        file_bytes: glb["file_bytes"].as_u64().unwrap_or(0),
    })
}
