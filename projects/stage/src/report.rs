//! 入口层报告：把场景、资产、GPU 资源与绘制计数写成 JSON，并做前后图比较。
//!
//! 报告只属于入口层，渲染层与场景层都不写盘。JSON 由手工拼接，不引入额外依赖。

use std::{fmt::Write as _, path::Path, sync::Arc};

use anyhow::{Result, ensure};
use glam::{Mat4, Vec3};
use stage::{
    asset::AssetData,
    camera::Camera,
    environment::DaylightEval,
    image_io,
    render::{BackendInfo, GpuResourceStats, LitStats, RenderStats},
    scene::{Aabb, SceneSnapshot},
};

const QUOTE: char = '\u{22}';
const BACKSLASH: char = '\u{5C}';
const NEWLINE: char = '\u{0A}';
const CARRIAGE: char = '\u{0D}';
const TAB: char = '\u{09}';

/// 一个已登记资产的报告条目。
pub struct AssetReport {
    pub id: String,
    pub path: String,
    pub request_count: usize,
    pub decode_count: usize,
    pub data: Arc<AssetData>,
}

/// 一次强制重载的结果。
pub struct ReloadRecord {
    pub id: String,
    pub path: String,
    pub ok: bool,
    pub error: Option<String>,
}

/// 与已有 PNG 的逐像素比较结果。
pub struct CompareReport {
    pub path: String,
    pub differing_pixels: u64,
    pub total_pixels: u64,
    pub bbox: Option<[u32; 4]>,
}

/// 自动昼夜参数报告；仅环境里显式配置了 `daylight` 时写出。
pub struct DaylightReport {
    pub enabled: bool,
    pub preset: &'static str,
    /// `--time`（开发固定时刻）或 `host`（宿主本地时间）。
    pub time_source: Option<&'static str>,
    /// 自动开启且取得时间样本时的求值结果。
    pub eval: Option<DaylightEval>,
}

/// 灯光与环境配置的报告条目：走哪条路径、配置摘要、HDRI 与未解释项。
pub struct LightingReport {
    /// 是否走光照路径。
    pub lit: bool,
    pub summary: String,
    pub hdri: Option<String>,
    pub ignored: Vec<String>,
    /// 自动昼夜参数；旧场景未配置时为 None 且不写 JSON 字段。
    pub daylight: Option<DaylightReport>,
}

/// 一次场景绘制的全部报告输入。
pub struct SceneReport<'a> {
    pub backend: &'a BackendInfo,
    pub width: u32,
    pub height: u32,
    pub camera: &'a Camera,
    pub snapshot: &'a SceneSnapshot,
    pub assets: &'a [AssetReport],
    pub reloads: &'a [ReloadRecord],
    pub gpu: GpuResourceStats,
    pub render: RenderStats,
    pub reverse_order: bool,
    pub lighting: &'a LightingReport,
    pub output: &'a Path,
    pub png_bytes: usize,
    pub frame_hash: u64,
    pub compare: Option<&'a CompareReport>,
}

/// 一次资产检查的报告输入。
pub struct InspectReport<'a> {
    pub path: &'a Path,
    pub data: &'a AssetData,
}

/// 帧像素的 FNV-1a 64 位哈希，用于前后图是否逐像素相同的断言。
pub fn frame_hash(rgba: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in rgba {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// 把本次帧与磁盘上的 PNG 逐像素比较。
pub fn compare_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<CompareReport> {
    let decoded = image_io::decode_png(path)?;
    ensure!(
        decoded.width == width && decoded.height == height,
        "比较图 {} 的尺寸 {}x{} 与本次 {}x{} 不一致",
        path.display(),
        decoded.width,
        decoded.height,
        width,
        height
    );
    let mut differing = 0u64;
    let mut bbox: Option<[u32; 4]> = None;
    for y in 0..height {
        for x in 0..width {
            let offset = (usize::try_from(y)? * usize::try_from(width)? + usize::try_from(x)?) * 4;
            if decoded.rgba[offset..offset + 4] != rgba[offset..offset + 4] {
                differing += 1;
                bbox = Some(match bbox {
                    None => [x, y, x, y],
                    Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                });
            }
        }
    }
    Ok(CompareReport {
        path: path.display().to_string(),
        differing_pixels: differing,
        total_pixels: u64::from(width) * u64::from(height),
        bbox,
    })
}

fn push_string(out: &mut String, value: &str) {
    out.push(QUOTE);
    for character in value.chars() {
        match character {
            QUOTE => {
                out.push(BACKSLASH);
                out.push(QUOTE);
            }
            BACKSLASH => {
                out.push(BACKSLASH);
                out.push(BACKSLASH);
            }
            NEWLINE => {
                out.push(BACKSLASH);
                out.push('n');
            }
            CARRIAGE => {
                out.push(BACKSLASH);
                out.push('r');
            }
            TAB => {
                out.push(BACKSLASH);
                out.push('t');
            }
            other if (other as u32) < 0x20 => {
                out.push(BACKSLASH);
                out.push('u');
                let _ = write!(out, "{:04x}", other as u32);
            }
            other => out.push(other),
        }
    }
    out.push(QUOTE);
}

fn push_f32(out: &mut String, value: f32) {
    if value.is_finite() {
        let _ = write!(out, "{value}");
    } else {
        out.push_str("null");
    }
}

fn push_vec3_array(out: &mut String, value: [f32; 3]) {
    out.push('[');
    for (index, component) in value.into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_f32(out, component);
    }
    out.push(']');
}

fn push_vec3(out: &mut String, value: Vec3) {
    out.push('[');
    for (index, component) in value.to_array().into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_f32(out, component);
    }
    out.push(']');
}

fn push_matrix(out: &mut String, matrix: &Mat4) {
    out.push('[');
    for (index, value) in matrix.to_cols_array().into_iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_f32(out, value);
    }
    out.push(']');
}

fn push_bounds(out: &mut String, bounds: &Aabb) {
    if bounds.is_empty() {
        out.push_str("null");
        return;
    }
    out.push_str("{\"min\":");
    push_vec3(out, bounds.min);
    out.push_str(",\"max\":");
    push_vec3(out, bounds.max);
    out.push('}');
}

fn push_list(out: &mut String, items: &[String]) {
    out.push('[');
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        push_string(out, item);
    }
    out.push(']');
}

/// 实例包围盒在屏幕上的像素矩形；包围盒在视锥后方时返回 None。
fn screen_bounds(camera: &Camera, bounds: &Aabb, width: u32, height: u32) -> Option<[f32; 4]> {
    if bounds.is_empty() {
        return None;
    }
    let view_projection = camera.view_projection();
    let mut rect: Option<[f32; 4]> = None;
    for corner in bounds.corners() {
        let clip = view_projection * corner.extend(1.0);
        if clip.w <= 1e-6 {
            continue;
        }
        let ndc = clip.truncate() / clip.w;
        let x = (ndc.x * 0.5 + 0.5) * width as f32;
        let y = (1.0 - (ndc.y * 0.5 + 0.5)) * height as f32;
        rect = Some(match rect {
            None => [x, y, x, y],
            Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
        });
    }
    rect.map(|[x0, y0, x1, y1]| {
        [
            x0.clamp(0.0, width as f32),
            y0.clamp(0.0, height as f32),
            x1.clamp(0.0, width as f32),
            y1.clamp(0.0, height as f32),
        ]
    })
}

fn push_asset_body(out: &mut String, data: &AssetData) {
    let stats = data.stats;
    let _ = write!(
        out,
        "\"scene_index\":{},\"used_default_scene\":{},\"nodes\":{},\"meshes\":{},\"primitives\":{},\"materials\":{},\"images\":{},\"vertices\":{},\"indices\":{},\"triangles\":{},\"texture_bytes\":{}",
        data.scene_index,
        data.used_default_scene,
        stats.nodes,
        stats.meshes,
        stats.primitives,
        stats.materials,
        stats.images,
        stats.vertices,
        stats.indices,
        stats.triangles,
        stats.texture_bytes
    );
    out.push_str(",\"bounds\":");
    push_bounds(out, &data.bounds);
    out.push_str(",\"unsupported\":");
    push_list(out, &data.unsupported);
    out.push_str(",\"skipped\":");
    push_list(out, &data.skipped);
}

/// 资产检查报告。
pub fn inspect_report_json(report: &InspectReport<'_>) -> String {
    let mut out = String::from("{\"path\":");
    push_string(&mut out, &report.path.display().to_string());
    out.push(',');
    push_asset_body(&mut out, report.data);
    out.push('}');
    out
}

/// 后端描述。
fn push_backend(out: &mut String, backend: &BackendInfo) {
    out.push_str("\"backend\":{\"name\":");
    push_string(out, &backend.name);
    out.push_str(",\"backend\":");
    push_string(out, &backend.backend);
    out.push_str(",\"device_type\":");
    push_string(out, &backend.device_type);
    out.push_str(",\"driver\":");
    push_string(out, &backend.driver);
    let _ = write!(out, ",\"software\":{}}}", backend.software);
}

/// 渲染目标尺寸与格式。
fn push_target(out: &mut String, width: u32, height: u32) {
    let _ = write!(
        out,
        ",\"target\":{{\"width\":{},\"height\":{},\"format\":\"Rgba8Unorm\"}}",
        width, height
    );
}

/// 相机参数。
fn push_camera(out: &mut String, camera: &Camera) {
    out.push_str(",\"camera\":{\"position\":");
    push_vec3(out, camera.position);
    out.push_str(",\"target\":");
    push_vec3(out, camera.target);
    out.push_str(",\"up\":");
    push_vec3(out, camera.up);
    let _ = write!(
        out,
        ",\"fov_y_degrees\":{},\"aspect\":{},\"near\":{},\"far\":{}}}",
        camera.fov_y_degrees, camera.aspect, camera.near, camera.far
    );
}

/// 逐实例的父节点、世界矩阵、世界包围盒与屏幕包围盒。
fn push_instances(out: &mut String, report: &SceneReport<'_>) {
    out.push_str(",\"instances\":[");
    for (index, instance) in report.snapshot.instances.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        push_string(out, instance.id.as_str());
        out.push_str(",\"asset\":");
        match &instance.asset {
            Some(asset) => push_string(out, asset.as_str()),
            None => out.push_str("null"),
        }
        out.push_str(",\"parent\":");
        match &instance.parent {
            Some(parent) => push_string(out, parent.as_str()),
            None => out.push_str("null"),
        }
        let _ = write!(out, ",\"visible\":{},\"world\":", instance.visible);
        push_matrix(out, &instance.world);
        out.push_str(",\"world_bounds\":");
        push_bounds(out, &instance.world_bounds);
        out.push_str(",\"screen_bounds\":");
        match screen_bounds(
            report.camera,
            &instance.world_bounds,
            report.width,
            report.height,
        ) {
            Some([x0, y0, x1, y1]) => {
                out.push('[');
                push_f32(out, x0);
                out.push(',');
                push_f32(out, y0);
                out.push(',');
                push_f32(out, x1);
                out.push(',');
                push_f32(out, y1);
                out.push(']');
            }
            None => out.push_str("null"),
        }
        out.push('}');
    }
    out.push(']');
}

/// 已登记资产的来源、缓存计数与结构。
fn push_assets(out: &mut String, assets: &[AssetReport]) {
    out.push_str(",\"assets\":[");
    for (index, asset) in assets.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        push_string(out, &asset.id);
        out.push_str(",\"path\":");
        push_string(out, &asset.path);
        let _ = write!(
            out,
            ",\"request_count\":{},\"decode_count\":{},",
            asset.request_count, asset.decode_count
        );
        push_asset_body(out, &asset.data);
        out.push('}');
    }
    out.push(']');
}

/// 强制重载的结果，失败时保留错误原文。
fn push_reloads(out: &mut String, reloads: &[ReloadRecord]) {
    out.push_str(",\"reloads\":[");
    for (index, reload) in reloads.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str("{\"id\":");
        push_string(out, &reload.id);
        out.push_str(",\"path\":");
        push_string(out, &reload.path);
        let _ = write!(out, ",\"ok\":{},\"error\":", reload.ok);
        match &reload.error {
            Some(message) => push_string(out, message),
            None => out.push_str("null"),
        }
        out.push('}');
    }
    out.push(']');
}

/// 资产级 GPU 资源汇总：assets 保留为物理分配数，同时单列逻辑引用与物理分配。
fn push_gpu(out: &mut String, gpu: &GpuResourceStats) {
    let _ = write!(
        out,
        ",\"gpu\":{{\"assets\":{},\"logical_assets\":{},\"physical_assets\":{},\"vertex_buffers\":{},\"index_buffers\":{},\"textures\":{},\"vertices\":{},\"indices\":{},\"texture_bytes\":{}}}",
        gpu.physical_assets,
        gpu.logical_assets,
        gpu.physical_assets,
        gpu.vertex_buffers,
        gpu.index_buffers,
        gpu.textures,
        gpu.vertices,
        gpu.indices,
        gpu.texture_bytes
    );
}

/// 本次绘制计数。
fn push_render(out: &mut String, render: &RenderStats, reverse_order: bool) {
    let _ = write!(
        out,
        ",\"render\":{{\"instances\":{},\"visible_instances\":{},\"draw_calls\":{},\"triangles\":{},\"reverse_order\":{}}}",
        render.instances,
        render.visible_instances,
        render.draw_calls,
        render.triangles,
        reverse_order
    );
}

/// 光照路径的计数；走无光照路径时为 null。
fn push_lit(out: &mut String, lit: Option<&LitStats>) {
    out.push_str(",\"lit\":");
    match lit {
        Some(stats) => {
            let _ = write!(
                out,
                "{{\"lights\":{},\"lights_dropped\":{},\"shadow_lights\":{},\"shadow_passes\":{},\"shadow_dropped\":{},\"opaque_draws\":{},\"mask_draws\":{},\"blend_draws\":{},\"environment\":{},\"samples\":{}}}",
                stats.lights,
                stats.lights_dropped,
                stats.shadow_lights,
                stats.shadow_passes,
                stats.shadow_dropped,
                stats.opaque_draws,
                stats.mask_draws,
                stats.blend_draws,
                stats.environment,
                stats.samples
            );
        }
        None => out.push_str("null"),
    }
}

/// 灯光与环境配置。
fn push_lighting(out: &mut String, lighting: &LightingReport) {
    let _ = write!(
        out,
        ",\"lighting\":{{\"path\":\"{}\",\"summary\":",
        if lighting.lit { "lit" } else { "unlit" }
    );
    push_string(out, &lighting.summary);
    out.push_str(",\"hdri\":");
    match &lighting.hdri {
        Some(path) => push_string(out, path),
        None => out.push_str("null"),
    }
    out.push_str(",\"ignored\":");
    push_list(out, &lighting.ignored);
    if let Some(daylight) = &lighting.daylight {
        out.push_str(",\"daylight\":{\"enabled\":");
        out.push_str(if daylight.enabled { "true" } else { "false" });
        out.push_str(",\"preset\":");
        push_string(out, daylight.preset);
        if let Some(eval) = &daylight.eval {
            out.push_str(",\"time\":");
            push_string(out, &eval.time.format());
            out.push_str(",\"time_source\":");
            match daylight.time_source {
                Some(source) => push_string(out, source),
                None => out.push_str("null"),
            }
            out.push_str(",\"direction\":");
            push_vec3_array(out, eval.direction);
            out.push_str(",\"intensity\":");
            push_f32(out, eval.intensity);
            out.push_str(",\"kelvin\":");
            push_f32(out, eval.kelvin);
            out.push_str(",\"color\":");
            push_vec3_array(out, eval.color);
            out.push_str(",\"elevation_deg\":");
            push_f32(out, eval.elevation_deg);
        }
        out.push('}');
    }
    out.push('}');
}

/// 输出图片路径、字节数与帧哈希。
fn push_image(out: &mut String, output: &Path, png_bytes: usize, frame_hash: u64) {
    out.push_str(",\"image\":{\"path\":");
    push_string(out, &output.display().to_string());
    let _ = write!(
        out,
        ",\"bytes\":{},\"frame_fnv1a64\":\"{:016x}\"}}",
        png_bytes, frame_hash
    );
}

/// 与已有 PNG 的逐像素比较结果。
fn push_compare(out: &mut String, compare: Option<&CompareReport>) {
    out.push_str(",\"compare\":");
    match compare {
        Some(compare) => {
            out.push_str("{\"path\":");
            push_string(out, &compare.path);
            let _ = write!(
                out,
                ",\"differing_pixels\":{},\"total_pixels\":{},\"bbox\":",
                compare.differing_pixels, compare.total_pixels
            );
            match compare.bbox {
                Some([x0, y0, x1, y1]) => {
                    let _ = write!(out, "[{x0},{y0},{x1},{y1}]");
                }
                None => out.push_str("null"),
            }
            out.push('}');
        }
        None => out.push_str("null"),
    }
}

/// 场景绘制报告。
pub fn scene_report_json(report: &SceneReport<'_>) -> String {
    let mut out = String::from("{");
    push_backend(&mut out, report.backend);
    push_target(&mut out, report.width, report.height);
    push_camera(&mut out, report.camera);
    out.push_str(",\"scene_bounds\":");
    push_bounds(&mut out, &report.snapshot.bounds);
    push_instances(&mut out, report);
    push_assets(&mut out, report.assets);
    push_reloads(&mut out, report.reloads);
    push_gpu(&mut out, &report.gpu);
    push_render(&mut out, &report.render, report.reverse_order);
    push_lit(&mut out, report.render.lit.as_ref());
    push_lighting(&mut out, report.lighting);
    push_image(&mut out, report.output, report.png_bytes, report.frame_hash);
    push_compare(&mut out, report.compare);
    out.push('}');
    out
}
