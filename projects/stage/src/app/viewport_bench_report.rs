//! 视口专项测量报告：环境/适配器、窗口视口、场景与画质、逐帧统计、缺失指标。

use serde_json::{Map, Value, json};
use stage::{
    camera::CameraPose,
    editor::TimeSource,
    render::RenderStats,
};

use super::{
    editor::{BOTTOM_H, LEFT_W, RIGHT_W, StageEditor, TOP_H},
    viewport_bench::{FrameSample, ViewportBenchState},
};

fn elapsed_ms(duration: std::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// 统计口径说明。
fn statistics_definition() -> Value {
    json!({
        "median": "升序排列后取中位；偶数个数取中间两数平均",
        "p95_p99": "nearest-rank：升序第 ceil(p/100*n) 个值（1 起始）",
        "mean": "算术平均",
        "min_max": "样本极值",
        "units": "毫秒（ms）"
    })
}

/// 对一组毫秒样本求统计；空样本时各字段为 null。
fn stats_json(values: &[f64]) -> Value {
    let mut sorted: Vec<f64> = values.iter().copied().filter(|value| value.is_finite()).collect();
    if sorted.is_empty() {
        return json!({
            "count": 0, "min": null, "max": null, "mean": null,
            "median": null, "p95": null, "p99": null,
        });
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let count = sorted.len();
    let mean = sorted.iter().sum::<f64>() / count as f64;
    let median = if count % 2 == 0 {
        (sorted[count / 2 - 1] + sorted[count / 2]) / 2.0
    } else {
        sorted[count / 2]
    };
    let percentile = |percent: f64| -> f64 {
        let rank = ((percent / 100.0) * count as f64).ceil() as usize;
        sorted[rank.saturating_sub(1).min(count - 1)]
    };
    json!({
        "count": count,
        "min": sorted[0],
        "max": sorted[count - 1],
        "mean": mean,
        "median": median,
        "p95": percentile(95.0),
        "p99": percentile(99.0),
    })
}

fn pose_json(pose: &CameraPose, aspect: f32) -> Value {
    let camera = pose.to_camera(aspect);
    json!({
        "position": pose.position.to_array(),
        "rotation_xyzw": pose.rotation.to_array(),
        "target": camera.target.to_array(),
        "fov_y_degrees": pose.fov_y_degrees,
        "near": pose.near,
        "far": pose.far,
        "target_distance": pose.target_distance,
    })
}

fn time_source_label(source: TimeSource) -> &'static str {
    match source {
        TimeSource::Fixed => "fixed",
        TimeSource::Host => "host",
        TimeSource::Unset => "unset",
    }
}

fn render_stats_json(stats: &RenderStats) -> Value {
    let lit = stats.lit.map(|lit| {
        json!({
            "lights": lit.lights,
            "lights_dropped": lit.lights_dropped,
            "shadow_lights": lit.shadow_lights,
            "shadow_passes": lit.shadow_passes,
            "shadow_dropped": lit.shadow_dropped,
            "opaque_draws": lit.opaque_draws,
            "mask_draws": lit.mask_draws,
            "blend_draws": lit.blend_draws,
            "environment": lit.environment,
            "samples": lit.samples,
        })
    });
    json!({
        "instances": stats.instances,
        "visible_instances": stats.visible_instances,
        "draw_calls": stats.draw_calls,
        "triangles": stats.triangles,
        "lit": lit,
    })
}

/// 构建视口测量报告（纯数据，不写盘）。
pub(super) fn build_report(editor: &StageEditor, bench: &ViewportBenchState) -> Value {
    let scale = if editor.scale.is_finite() && editor.scale > 0.0 {
        editor.scale
    } else {
        1.0
    };
    let layout = &editor.layout;
    let window_logical_measured = (
        layout.width + LEFT_W + RIGHT_W,
        layout.height + TOP_H + BOTTOM_H,
    );
    let window_px_measured = (
        window_logical_measured.0 * scale,
        window_logical_measured.1 * scale,
    );
    let (viewport_logical_w, viewport_logical_h) = editor.viewport_logical();

    let backend = editor.gpu.as_ref().map(|gpu| {
        let info = gpu.info();
        json!({
            "name": info.name,
            "backend": info.backend,
            "device_type": info.device_type,
            "driver": info.driver,
            "software": info.software,
        })
    });
    let software_fallback = editor.gpu.as_ref().map(|gpu| gpu.info().software);
    let gpu_resources = editor.gpu.as_ref().map(|gpu| {
        let stats = gpu.resources().gpu_stats();
        json!({
            "logical_assets": stats.logical_assets,
            "physical_assets": stats.physical_assets,
            "vertex_buffers": stats.vertex_buffers,
            "index_buffers": stats.index_buffers,
            "textures": stats.textures,
            "vertices": stats.vertices,
            "indices": stats.indices,
            "texture_bytes": stats.texture_bytes,
            "environment_texture_count": gpu.resources().environment_count(),
            "registered_asset_ids": gpu.resources().asset_ids().iter().map(|id| id.as_str().to_string()).collect::<Vec<_>>(),
        })
    });

    let session = &editor.session;
    let config = session.lighting_config();
    let snapshot = session.snapshot().ok();
    let (object_count, object_ids, asset_ref_counts) = match &snapshot {
        Some(snapshot) => {
            let ids: Vec<String> = snapshot
                .instances
                .iter()
                .map(|instance| instance.id.as_str().to_string())
                .collect();
            let refcounts: Map<String, Value> = snapshot
                .asset_refcounts
                .iter()
                .map(|(asset, count)| (asset.as_str().to_string(), json!(*count)))
                .collect();
            (Some(snapshot.instances.len()), ids, Some(Value::Object(refcounts)))
        }
        None => (None, Vec::new(), None),
    };
    let asset_ids: Vec<String> = session
        .asset_ids()
        .into_iter()
        .map(|id| id.as_str().to_string())
        .collect();
    let camera = session.camera();
    let rect = session.render_rect();
    let output_aspect = session.output_aspect().map(|aspect| aspect.as_str());

    let intervals: Vec<f64> = bench
        .samples
        .iter()
        .filter_map(|sample| sample.interval_ms)
        .collect();
    let frame_total: Vec<f64> = bench.samples.iter().map(|s| s.frame_total_ms).collect();
    let render_total: Vec<f64> = bench.samples.iter().map(|s| s.render_total_ms).collect();
    let asset_sync: Vec<f64> = bench.samples.iter().map(|s| s.asset_sync_ms).collect();
    let lighting: Vec<f64> = bench.samples.iter().map(|s| s.lighting_ms).collect();
    let snapshot_ms: Vec<f64> = bench.samples.iter().map(|s| s.snapshot_ms).collect();
    let viewport_render: Vec<f64> = bench.samples.iter().map(|s| s.viewport_render_ms).collect();
    let cpu_convert: Vec<f64> = bench.samples.iter().map(|s| s.cpu_convert_ms).collect();
    let window_ms = match (bench.samples.first(), bench.samples.last()) {
        (Some(first), Some(last)) => {
            (last.end_since_sample_ms - first.start_since_sample_ms).max(0.0)
        }
        _ => 0.0,
    };
    let sampling_elapsed_ms = match (bench.sample_started, bench.finished_at) {
        (Some(started), Some(finished)) => elapsed_ms(finished.duration_since(started)),
        _ => 0.0,
    };
    let effective_fps = if window_ms > 0.0 {
        bench.samples.len() as f64 / (window_ms / 1000.0)
    } else {
        0.0
    };
    let warmup_actual_ms = match (bench.warmup_started, bench.sample_started) {
        (Some(started), Some(ended)) => elapsed_ms(ended.duration_since(started)),
        _ => 0.0,
    };

    let expected_px = bench.options.expect_viewport_px;
    let matches_expected = expected_px.map(|(w, h)| editor.viewport_px == (w, h));
    let samples: Vec<Value> = bench.samples.iter().map(sample_json).collect();
    let last_stats = bench.last_stats.as_ref().map(render_stats_json);
    let aspect_for_pose = camera.aspect;

    let (time_source, time_sample) = (
        time_source_label(session.effective_time_source()),
        session.effective_time_sample().map(|sample| sample.format()),
    );

    json!({
        "tool": "stage-editor --viewport-bench",
        "version": env!("CARGO_PKG_VERSION"),
        "generated_local_time": local_time_label(),
        "environment": {
            "stage_version": env!("CARGO_PKG_VERSION"),
            "build_profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "platform": std::env::consts::OS,
            "os_version": os_description(),
            "processor_identifier": std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into()),
            "logical_processors": std::thread::available_parallelism().map(|n| n.get()).ok(),
            "process_id": std::process::id(),
            "backend": backend,
            "software_fallback": software_fallback,
            "gpu_unavailable": bench.gpu_unavailable || editor.gpu.is_none(),
        },
        "options": {
            "scene": session.document_path().map(|path| path.display().to_string()),
            "report": bench.options.report.display().to_string(),
            "window_logical_requested": [bench.window_logical.0, bench.window_logical.1],
            "warmup_ms": bench.options.warmup_ms,
            "sample_ms": bench.options.sample_ms,
            "yaw_rate_dps": bench.options.yaw_rate_dps,
            "pitch_rate_dps": bench.options.pitch_rate_dps,
            "timer_wait_ms": bench.options.timer_wait_ms,
            "expect_viewport_px": expected_px.map(|(w, h)| json!([w, h])),
        },
        "window": {
            "scale": scale,
            "window_logical_measured": [window_logical_measured.0, window_logical_measured.1],
            "window_px_measured": [window_px_measured.0, window_px_measured.1],
            "viewport_logical": [viewport_logical_w, viewport_logical_h],
            "viewport_px": [editor.viewport_px.0, editor.viewport_px.1],
            "layout_logical": {
                "x": layout.x, "y": layout.y, "width": layout.width, "height": layout.height,
            },
            "expect_viewport_px": expected_px.map(|(w, h)| json!([w, h])),
            "matches_expected_viewport": matches_expected,
        },
        "scene": {
            "document_path": session.document_path().map(|path| path.display().to_string()),
            "object_count": object_count,
            "object_ids": object_ids,
            "asset_ids": asset_ids,
            "asset_ref_counts": asset_ref_counts,
            "cache_entries": editor.cache.len(),
            "camera": {
                "active_id": session.active_camera(),
                "default_id": session.default_camera_id(),
                "position": camera.position.to_array(),
                "target": camera.target.to_array(),
                "up": camera.up.to_array(),
                "fov_y_degrees": camera.fov_y_degrees,
                "aspect": camera.aspect,
                "near": camera.near,
                "far": camera.far,
                "presets": session.camera_presets().iter().map(|preset| preset.id.clone()).collect::<Vec<_>>(),
            },
            "lighting": {
                "lit": config.is_lit(),
                "summary": config.summary(),
                "daylight_enabled": config.daylight_enabled(),
            },
        },
        "quality": {
            "time_source": time_source,
            "time_sample": time_sample,
            "lighting_lit": config.is_lit(),
            "output_aspect": output_aspect,
            "render_rect_px": [rect.x, rect.y, rect.width, rect.height],
            "viewport_px": [editor.viewport_px.0, editor.viewport_px.1],
            "sample_count": 1,
            "sample_count_note": "GpuState::render 使用 RenderOptions::default()，光照路径 MSAA 采样数 1",
            "readback_sync": "同步阻塞读回：提交绘制后 device.poll(wait_indefinitely) 等待映射，再拷贝 RGBA",
        },
        "first_frame": {
            "definition": "从进程入口 run_from_args 开始到真实窗口内首帧渲染并完成像素转换的时刻；包含参数解析、资产解码、GPU 初始化、窗口创建、布局与首帧渲染",
            "launch_to_first_frame_ms": bench.first_frame_since_launch_ms,
            "window_created_to_first_frame_ms": bench.first_frame_since_window_ms,
        },
        "warmup": {
            "configured_ms": bench.options.warmup_ms,
            "actual_ms": warmup_actual_ms,
            "frames": bench.warmup_frames,
            "counted_in_stats": false,
        },
        "motion": {
            "kind": "continuous_orbit_timer_real_dt",
            "definition": "真实窗口事件循环中每帧渲染后由定时器唤醒，按真实经过秒数 dt 派发 Command::ViewOrbit（yaw/pitch 速率 × dt），并递增重绘版本",
            "yaw_rate_dps": bench.options.yaw_rate_dps,
            "pitch_rate_dps": bench.options.pitch_rate_dps,
            "timer_wait_ms": bench.options.timer_wait_ms,
            "start_pose": bench.start_pose.as_ref().map(|pose| pose_json(pose, aspect_for_pose)),
            "end_pose": bench.end_pose.as_ref().map(|pose| pose_json(pose, aspect_for_pose)),
        },
        "sample": {
            "configured_ms": bench.options.sample_ms,
            "window_ms": window_ms,
            "sampling_elapsed_ms": sampling_elapsed_ms,
            "frames": bench.samples.len(),
            "effective_fps": effective_fps,
            "fps_definition": "采样窗口内真实窗口事件循环完成的帧数 ÷ 首帧开始到末帧结束的墙钟秒数（window_ms）；不是离屏吞吐，也不是脚本定步",
            "statistics_definition": statistics_definition(),
            "frame_interval_ms": stats_json(&intervals),
            "frame_total_ms": stats_json(&frame_total),
            "render_total_ms": stats_json(&render_total),
            "asset_sync_ms": stats_json(&asset_sync),
            "lighting_ms": stats_json(&lighting),
            "snapshot_ms": stats_json(&snapshot_ms),
            "viewport_render_call_ms": stats_json(&viewport_render),
            "cpu_pixel_convert_ms": stats_json(&cpu_convert),
        },
        "samples": samples,
        "render_stats_last": last_stats,
        "gpu_resources": gpu_resources,
        "memory": {
            "start": bench.memory_start,
            "end": bench.memory_end,
            "note": "Win32 进程内存（本进程工作集/提交），不是显存；显存趋势见 A82 离屏报告 DXGI/wgpu 分配器指标",
        },
        "errors": {
            "messages": bench.errors,
            "total_count": bench.error_count,
            "problems": bench.problem_summary(),
        },
        "warnings": bench.warnings,
        "missing_metrics": {
            "gpu_pass_timings_ms": "未启用 wgpu 时间戳查询，无法拆分 GPU 各绘制/阴影 pass 的执行耗时",
            "gpu_execution_vs_readback_wait_ms": "viewport_render_call_ms 包含命令提交、device.poll 阻塞等待 GPU 执行与映射、RGBA 行去填充与 16:9 视口合成，未细分 GPU 执行与等待",
            "letterbox_compose_ms": "固定 16:9 画幅的视口合成（compose_frame_in_rect）在渲染层内部完成，未改动渲染器拆出，包含在 viewport_render_call_ms",
            "gpui_paint_present_vsync_ms": "GPUI 将 RenderImage 绘制到窗口、合成器呈现与 vsync 等待未单独插桩，体现在 frame_interval_ms 与 frame_total_ms 的差值中",
            "os_input_to_frame_latency_ms": "运镜由定时器按真实 dt 驱动，不是 OS 鼠标输入事件，不含输入到帧延迟",
            "window_occlusion_and_focus": "未查询窗口遮挡/前台焦点状态；测量窗口不主动抢焦点，但系统调度与其他进程可能影响帧耗时",
            "gpu_memory_per_process_bytes": "本报告不采集显存；进程内存见 memory 字段，显存预算/用量与 wgpu 分配见 A82 离屏报告",
        },
        "notes": [
            "本报告来自真实 stage-editor 窗口事件循环，不是离屏吞吐或脚本定步；可与离屏基线对照但不能混用",
            "Debug 与 Release 分别构建同一代码、同一场景与参数独立测量",
            "测量期间不关闭或操控其他预览窗口；并发进程与干扰在外部 07 记录中登记",
        ],
    })
}

fn sample_json(sample: &FrameSample) -> Value {
    json!({
        "frame": sample.index,
        "start_ms": sample.start_since_sample_ms,
        "end_ms": sample.end_since_sample_ms,
        "interval_ms": sample.interval_ms,
        "since_launch_ms": sample.since_launch_ms,
        "render_total_ms": sample.render_total_ms,
        "asset_sync_ms": sample.asset_sync_ms,
        "lighting_ms": sample.lighting_ms,
        "snapshot_ms": sample.snapshot_ms,
        "viewport_render_ms": sample.viewport_render_ms,
        "cpu_convert_ms": sample.cpu_convert_ms,
        "frame_total_ms": sample.frame_total_ms,
        "camera_position": sample.camera_position,
        "camera_target": sample.camera_target,
        "viewport_px": sample.viewport_px,
        "warnings": sample.warnings,
    })
}

fn local_time_label() -> Value {
    match stage::environment::host_local_time() {
        Ok(sample) => Value::String(sample.format()),
        Err(_) => Value::Null,
    }
}

#[cfg(windows)]
mod platform {
    use core::ffi::c_void;
    use std::mem::MaybeUninit;

    use super::Value;

    #[repr(C)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform_id: u32,
        csd_version: [u16; 128],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            size: u32,
        ) -> i32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }

    pub fn process_memory() -> Value {
        let mut counters: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
        counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        // SAFETY: 传入本进程伪句柄与有效缓冲，API 只写入该缓冲。
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
        if ok == 0 {
            return Value::Null;
        }
        serde_json::json!({
            "working_set_bytes": counters.working_set_size as u64,
            "private_bytes": counters.pagefile_usage as u64,
            "peak_working_set_bytes": counters.peak_working_set_size as u64,
            "page_fault_count": counters.page_fault_count,
            "source": "Win32 K32GetProcessMemoryInfo（本进程）",
        })
    }

    pub fn os_description() -> String {
        let mut info = MaybeUninit::<OsVersionInfoW>::zeroed();
        let size = std::mem::size_of::<OsVersionInfoW>() as u32;
        // SAFETY: RtlGetVersion 写入调用方结构；先填结构大小。
        unsafe {
            let pointer = info.as_mut_ptr();
            (*pointer).size = size;
            let status = RtlGetVersion(pointer);
            let info = info.assume_init();
            if status == 0 {
                return format!("Windows {}.{}.{}", info.major, info.minor, info.build);
            }
        }
        std::env::consts::OS.to_string()
    }
}

#[cfg(not(windows))]
mod platform {
    use super::Value;

    pub fn process_memory() -> Value {
        Value::Null
    }

    pub fn os_description() -> String {
        std::env::consts::OS.to_string()
    }
}

pub(super) use platform::{os_description, process_memory};
