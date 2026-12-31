//! 探针共用的场景加载与缓存统计：带耗时打开、资产缓存计数与探针环境描述。

use std::{
    path::Path,
    sync::Arc,
    time::Instant,
};

use anyhow::Result;
use serde_json::{Value, json};
use stage::{
    asset::{AssetCache, AssetData},
    editor::EditorSession,
    persist,
    render::GpuContext,
};

use super::metrics::{self, MetricsContext};

/// 带耗时打开场景：返回打开总耗时与每次 loader 调用的资产路径、耗时（毫秒）。
pub fn open_scene_timed(
    session: &mut EditorSession,
    cache: &mut AssetCache,
    path: &Path,
) -> Result<(f64, Vec<(String, f64)>)> {
    let mut calls = Vec::new();
    let started = Instant::now();
    {
        let mut loader = |asset_path: &Path| -> Result<Arc<AssetData>> {
            let call_started = Instant::now();
            let result = cache.load(asset_path);
            calls.push((
                asset_path.display().to_string(),
                call_started.elapsed().as_secs_f64() * 1000.0,
            ));
            result
        };
        persist::open_scene_file(session, path, &mut loader)?;
    }
    let open_ms = started.elapsed().as_secs_f64() * 1000.0;
    Ok((open_ms, calls))
}

/// 资产缓存总体与按路径的请求、解码、失败次数。
pub fn cache_json(cache: &AssetCache) -> Value {
    let paths = cache.paths();
    let mut requests = 0usize;
    let mut decodes = 0usize;
    let mut failures = 0usize;
    let mut entries = Vec::with_capacity(paths.len());
    for path in &paths {
        let request = cache.request_count(path);
        let decode = cache.decode_count(path);
        let failure = cache.failure_count(path);
        requests += request;
        decodes += decode;
        failures += failure;
        entries.push(json!({
            "path": path.display().to_string(),
            "request_count": request,
            "decode_count": decode,
            "failure_count": failure,
        }));
    }
    json!({
        "entries": cache.len(),
        "requests": requests,
        "decodes": decodes,
        "failures": failures,
        "paths": entries,
    })
}

/// 缓存汇总增量（warm 重开前后对比）。
pub fn cache_delta(before: &Value, after: &Value) -> Value {
    let pick = |value: &Value, key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
    json!({
        "requests": pick(after, "requests").saturating_sub(pick(before, "requests")),
        "decodes": pick(after, "decodes").saturating_sub(pick(before, "decodes")),
        "failures": pick(after, "failures").saturating_sub(pick(before, "failures")),
        "entries": pick(after, "entries").saturating_sub(pick(before, "entries")),
    })
}

/// 探针环境描述：环境信息、显存探针身份与生成本地时间。
pub fn environment_json(context: &GpuContext, metrics: &MetricsContext) -> Value {
    let mut env = metrics::environment_info(context);
    if let Some(object) = env.as_object_mut() {
        object.insert("video_memory_probe".into(), metrics.probe_json());
        if let Some(error) = metrics.probe_error() {
            object.insert("video_memory_probe_error".into(), Value::String(error.into()));
        }
        object.insert("generated_local_time".into(), metrics::local_time_json());
    }
    env
}

/// 快速加载调用汇总：loader 调用次数与总耗时。
pub fn loader_calls_ms(calls: &[(String, f64)]) -> f64 {
    calls.iter().map(|(_, ms)| *ms).sum()
}

/// 把 loader 调用写成 JSON 数组（路径、耗时）。
pub fn loader_calls_json(calls: &[(String, f64)]) -> Value {
    Value::Array(
        calls
            .iter()
            .map(|(path, ms)| json!({"path": path, "ms": ms}))
            .collect(),
    )
}

/// 本机时间快照标签；用于步骤记录。
pub fn now_local_time() -> Value {
    metrics::local_time_json()
}
