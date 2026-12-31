//! 场景切换探测的报告构造与汇总校验（与 `--switch-loop` 执行逻辑分离）。

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use stage::cli::SwitchLoopArgs;

use stage::image_io;

#[allow(clippy::too_many_arguments)]
pub(super) fn cycle_summary(
    round: u32,
    a_step: &Value,
    b_step: &Value,
    a_initial_fingerprint: &Value,
    a_initial_objects: &Value,
    a_initial_camera: &Value,
    a_initial_hash: &Value,
    previous_b: Option<&Value>,
) -> Value {
    let a_objects_match = a_step["snapshot_fingerprint"] == *a_initial_fingerprint
        && a_step["objects"] == *a_initial_objects;
    let a_camera_match = a_step["camera"] == *a_initial_camera;
    let b_objects_match = previous_b.is_none_or(|previous| previous == &b_step["snapshot_fingerprint"]);
    let stale_clean = a_step["stale"]["clean"].as_bool().unwrap_or(false)
        && b_step["stale"]["clean"].as_bool().unwrap_or(false);
    let pick_gpu = |step: &Value| json!({
        "logical_assets": step["gpu"]["logical_assets"],
        "physical_assets": step["gpu"]["physical_assets"],
        "vertex_buffers": step["gpu"]["vertex_buffers"],
        "index_buffers": step["gpu"]["index_buffers"],
        "textures": step["gpu"]["textures"],
        "texture_bytes": step["gpu"]["texture_bytes"],
    });
    json!({
        "round": round,
        "a_objects_match_initial": a_objects_match,
        "a_camera_match_initial": a_camera_match,
        "a_frame_hash": a_step["frame_hash"],
        "a_frame_hash_match_initial": a_step["frame_hash"] == *a_initial_hash,
        "b_objects_match_previous_b": b_objects_match,
        "b_frame_hash": b_step["frame_hash"],
        "a_object_count": a_step["object_count"],
        "b_object_count": b_step["object_count"],
        "a_object_ids": step_object_ids(a_step),
        "b_object_ids": step_object_ids(b_step),
        "a_asset_ids": step_asset_ids(a_step),
        "b_asset_ids": step_asset_ids(b_step),
        "a_asset_ref_counts": a_step["asset_ref_counts"],
        "b_asset_ref_counts": b_step["asset_ref_counts"],
        "a_gpu": pick_gpu(a_step),
        "b_gpu": pick_gpu(b_step),
        "a_sync": a_step["sync"],
        "b_sync": b_step["sync"],
        "a_memory": a_step["memory"],
        "b_memory": b_step["memory"],
        "stale_clean": stale_clean,
    })
}

fn step_object_ids(step: &Value) -> Vec<String> {
    step["objects"]
        .as_array()
        .map(|objects| {
            objects
                .iter()
                .filter_map(|object| object["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn step_asset_ids(step: &Value) -> Vec<String> {
    step["asset_refs"]
        .as_array()
        .map(|refs| {
            refs.iter()
                .filter_map(|entry| entry["id"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn compact_state(state: &Value, frame_hash: Option<&str>) -> Value {
    let camera = &state["camera"];
    json!({
        "document_path": state["document_path"],
        "snapshot_fingerprint": state["snapshot_fingerprint"],
        "object_count": state["object_count"],
        "object_ids": state["objects"].as_array().map(|objects| objects.iter().filter_map(|object| object["id"].as_str()).collect::<Vec<_>>()),
        "asset_ids": state["asset_ids"],
        "active_camera": camera["active_id"],
        "default_camera": camera["default_id"],
        "camera_position": camera["position"],
        "camera_target": camera["target"],
        "camera_view_projection": camera["view_projection"],
        "frame_hash": frame_hash,
    })
}

pub(super) fn preserved_flags(
    before: &Value,
    after: &Value,
    before_hash: &str,
    after_hash: Option<&str>,
) -> Value {
    let objects_unchanged = before["snapshot_fingerprint"] == after["snapshot_fingerprint"]
        && before["objects"] == after["objects"];
    let camera_unchanged = before["camera"] == after["camera"];
    let document_unchanged = before["document_path"] == after["document_path"];
    let asset_ids_unchanged = before["asset_ids"] == after["asset_ids"];
    let state_unchanged = before == after;
    let frame_unchanged = after_hash == Some(before_hash);
    let stale_clean = after["stale"]["clean"].as_bool().unwrap_or(false);
    let all = objects_unchanged
        && camera_unchanged
        && document_unchanged
        && asset_ids_unchanged
        && state_unchanged
        && frame_unchanged
        && stale_clean;
    json!({
        "objects_unchanged": objects_unchanged,
        "camera_unchanged": camera_unchanged,
        "document_unchanged": document_unchanged,
        "asset_ids_unchanged": asset_ids_unchanged,
        "state_unchanged": state_unchanged,
        "frame_unchanged": frame_unchanged,
        "stale_clean": stale_clean,
        "all": all,
    })
}

pub(super) fn summarize(run: &super::switch::RunOutput, args: &SwitchLoopArgs) -> Value {
    let cycles = &run.cycles;
    let a_objects_repeatable = cycles
        .iter()
        .all(|cycle| cycle["a_objects_match_initial"].as_bool().unwrap_or(false));
    let a_camera_repeatable = cycles
        .iter()
        .all(|cycle| cycle["a_camera_match_initial"].as_bool().unwrap_or(false));
    let a_hash_repeatable = cycles
        .iter()
        .all(|cycle| cycle["a_frame_hash_match_initial"].as_bool().unwrap_or(false));
    let b_objects_repeatable = cycles
        .iter()
        .all(|cycle| cycle["b_objects_match_previous_b"].as_bool().unwrap_or(false));
    let stale_clean = run
        .records
        .iter()
        .all(|step| step["stale"]["clean"].as_bool().unwrap_or(false));
    let corrupt_expected = run
        .corrupt
        .iter()
        .all(|attempt| attempt["failed_as_expected"].as_bool().unwrap_or(false));
    let corrupt_preserved = run
        .corrupt
        .iter()
        .all(|attempt| attempt["preserved"]["all"].as_bool().unwrap_or(false));
    let video_available = run
        .records
        .iter()
        .all(|step| !step["memory"]["video_memory"].is_null());
    json!({
        "rounds_completed": args.rounds,
        "steps_total": run.records.len(),
        "a_objects_repeatable_all_rounds": a_objects_repeatable,
        "a_camera_repeatable_all_rounds": a_camera_repeatable,
        "a_frame_hash_repeatable_all_rounds": a_hash_repeatable,
        "b_objects_repeatable_all_rounds": b_objects_repeatable,
        "stale_resources_clean_all_steps": stale_clean,
        "corrupt_attempts_total": run.corrupt.len(),
        "corrupt_failed_as_expected_all": corrupt_expected,
        "corrupt_preserved_all": corrupt_preserved,
        "video_memory_available_all_steps": video_available,
    })
}

pub(super) fn verify_summary(summary: &Value) -> Result<()> {
    let mut failures = Vec::new();
    if summary["stale_resources_clean_all_steps"] != json!(true) {
        failures.push("存在旧场景 GPU 资产残留或缺少 GPU 登记");
    }
    if summary["a_objects_repeatable_all_rounds"] != json!(true)
        || summary["a_camera_repeatable_all_rounds"] != json!(true)
    {
        failures.push("回到 A 后的存活对象或默认/活动机位与初始不一致");
    }
    if summary["corrupt_failed_as_expected_all"] != json!(true) {
        failures.push("损坏场景未被拒绝打开");
    }
    if summary["corrupt_preserved_all"] != json!(true) {
        failures.push("损坏场景失败后当前场景、机位或画面被改变");
    }
    if !failures.is_empty() {
        bail!("场景切换探测未通过：{}", failures.join("；"));
    }
    Ok(())
}

pub(super) fn planned_shots(args: &SwitchLoopArgs) -> Vec<PathBuf> {
    let Some(dir) = &args.shots_dir else {
        return Vec::new();
    };
    let mut paths = vec![dir.join("a0.png")];
    for round in 1..=args.rounds {
        paths.push(dir.join(format!("b{round:02}.png")));
        paths.push(dir.join(format!("a{round:02}.png")));
    }
    paths
}

pub(super) fn write_shots(
    args: &SwitchLoopArgs,
    paths: &[PathBuf],
    bytes: &[Option<Vec<u8>>],
) -> Result<Vec<String>> {
    let Some(dir) = &args.shots_dir else {
        return Ok(Vec::new());
    };
    std::fs::create_dir_all(dir)
        .with_context(|| format!("创建截图目录 {} 失败", dir.display()))?;
    let mut written = Vec::new();
    for (path, data) in paths.iter().zip(bytes) {
        let Some(data) = data else {
            continue;
        };
        image_io::write_atomic(path, data)?;
        written.push(path.display().to_string());
    }
    Ok(written)
}
