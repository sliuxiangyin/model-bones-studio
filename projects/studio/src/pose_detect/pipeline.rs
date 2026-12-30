//! 取景 → 检测 → 报告：把三步串成一条链路。
//!
//! 视口里的自动识别与命令行 `--detect-pose` 走同一条链路，避免两套实现
//! 给出不同结论。

use std::path::Path;

use anyhow::Result;

use super::candidates::build_candidates;
use super::detect::{PoseDetection, PoseLandmarker};
use super::mapping;
use super::sanity::{self, Verdict};
use super::shot::{BodyShotOptions, body_shot};
use crate::loader::{CoarseRegions, LoadedCharacter};
use crate::face_shot::FaceFrame;
use crate::runtime;

/// 人体检测模型文件。
const POSE_MODEL: &str = "runtime/models/pose_landmarker_lite.task";

/// 取一帧全身图并跑一次人体检测。
pub fn detect_pose(
    model_path: &Path,
    options: &BodyShotOptions,
) -> Result<(FaceFrame, Vec<PoseDetection>, LoadedCharacter)> {
    use std::sync::{Mutex, mpsc};
    // VIDEO mode carries tracking state. Create a fresh detector per character,
    // keep the FFI handle on its creator thread, and cap concurrent closes at two.
    type Job = Box<dyn FnOnce() + Send>;
    static POOL: Mutex<Option<mpsc::SyncSender<Job>>> = Mutex::new(None);
    let start = std::time::Instant::now();
    let (frame, loaded) = body_shot(model_path, options)?;
    let path = model_path.to_owned();
    let mark = move |stage: &str, start: std::time::Instant| {
        let elapsed = start.elapsed();
        model_core::arp::binding_store::timing(&path, &format!("身体检测 / {stage}"), elapsed);
        if std::env::var_os("MBS_LOAD_PROFILE").is_some() {
            eprintln!("[pose] {stage}: {} ms", elapsed.as_millis());
        }
    };
    mark("取景", start);
    let model = runtime::resource(POSE_MODEL)?;
    let sender = {
        let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());
        if pool.is_none() {
            let (tx, rx) = mpsc::sync_channel::<Job>(0);
            let rx = std::sync::Arc::new(Mutex::new(rx));
            for i in 0..2 {
                let rx = rx.clone();
                std::thread::Builder::new().name(format!("pose-{i}")).spawn(move || loop {
                    let job = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = job else { break };
                    job();
                })?;
            }
            *pool = Some(tx);
        }
        pool.as_ref().unwrap().clone()
    };
    let (tx, rx) = mpsc::channel();
    let queued = std::time::Instant::now();
    sender.send(Box::new(move || {
        mark("等待检测器", queued);
        let init = std::time::Instant::now();
        let mut landmarker = match PoseLandmarker::new(&model) {
            Ok(detector) => detector,
            Err(err) => { let _ = tx.send(Err(err)); return; }
        };
        mark("初始化", init);
        let start = std::time::Instant::now();
        let result = landmarker.detect(frame.width, frame.height, &frame.color);
        mark("推理", start);
        let _ = tx.send(result.map(|detections| (frame, detections)));
        let close = std::time::Instant::now();
        drop(landmarker);
        mark("后台释放", close);
    })).map_err(|_| anyhow::anyhow!("身体识别工作线程不可用"))?;
    let (frame, detections) = rx.recv()??;
    Ok((frame, detections, loaded))
}

pub(super) fn checked_candidates(frame: &FaceFrame, detection: &PoseDetection, coarse: &CoarseRegions) -> Vec<super::candidates::ShaCandidate> {
    let mut candidates = build_candidates(frame, detection, body_height(frame));
    for c in &mut candidates {
        // A coarse disagreement warrants review, never fabricate measured landmarks.
        if coarse.recover_anchor(c.id, c.position).is_some() {
            c.confidence = c.confidence.min(0.25);
        }
    }
    candidates
}

/// 检测结果的文字报告。
///
/// 手臂高度用图像 y（向下为正）比较肩与腕：两者接近是 T-Pose，腕明显更低是
/// A-Pose。这只是**读数**，正式的姿态判定在 `sanity.rs`。
pub fn format_report(detections: &[PoseDetection], frame: &FaceFrame, coarse: &CoarseRegions) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "=== pose detect · {}x{} · {} body parts ===\n",
        frame.width,
        frame.height,
        frame.part_bounds.len()
    ));
    if detections.is_empty() {
        out.push_str("  no human detected: 模型可能不是人体，或取景 / 朝向不对\n");
        return out;
    }
    for (person, detection) in detections.iter().enumerate() {
        out.push_str(&format!(
            "--- person {} · {} landmarks ---\n",
            person,
            detection.landmarks.len()
        ));
        for (index, point) in detection.landmarks.iter().enumerate() {
            let visibility = point
                .visibility
                .map(|value| format!("{value:.2}"))
                .unwrap_or_else(|| "-".into());
            out.push_str(&format!(
                "  {:>2} {:<14} x={:.4} y={:.4} z={:+.4} vis={}\n",
                index,
                mapping::landmark_name(index),
                point.x,
                point.y,
                point.z,
                visibility
            ));
        }
        if let Some(arm) = arm_readout(detection) {
            out.push_str(&format!("  arm: {arm}\n"));
        }
        // SHA 候选点 + 合理性校验。
        let candidates = checked_candidates(frame, detection, coarse);
        out.push_str(&format!("--- sha candidates ({}) ---\n", candidates.len()));
        for candidate in &candidates {
            out.push_str(&format!(
                "  {:<12} ({:+.4},{:+.4},{:+.4}) conf={:.2}{}\n",
                candidate.id,
                candidate.position.x,
                candidate.position.y,
                candidate.position.z,
                candidate.confidence,
                if candidate.derived { " derived" } else { "" }
            ));
        }
        match sanity::check(&candidates) {
            Verdict::Ok => out.push_str("  sanity: ok\n"),
            Verdict::Rejected(problems) => {
                for problem in problems {
                    out.push_str(&format!("  sanity: {problem}\n"));
                }
            }
        }
    }
    out
}

/// 肩与腕的图像高度差，用来粗看是 T-Pose 还是 A-Pose。
fn arm_readout(detection: &PoseDetection) -> Option<String> {
    use super::mapping::index;
    let shoulder = detection.landmarks.get(index::SHOULDER_L)?;
    let wrist = detection.landmarks.get(index::WRIST_L)?;
    let drop = (wrist.y - shoulder.y) * 100.0;
    let kind = if drop.abs() < 8.0 {
        "T-Pose 倾向"
    } else if drop > 0.0 {
        "A-Pose 倾向（腕低于肩）"
    } else {
        "腕高于肩"
    };
    Some(format!("左腕比左肩低 {drop:.1}% 画面高 → {kind}"))
}

/// 身体高度（SHA 空间，脚底到头顶），用于按比例推导头部位置。
pub fn body_height(frame: &FaceFrame) -> f32 {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for (_, _, _, part_min, part_max) in &frame.part_bounds {
        min = min.min(part_min.y).min(part_max.y);
        max = max.max(part_min.y).max(part_max.y);
    }
    (max - min).max(1e-5)
}
