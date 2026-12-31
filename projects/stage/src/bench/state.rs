//! 探针状态快照：对象、资源引用、相机、灯光、GPU 计数与陈旧资源核对。

use std::collections::BTreeSet;

use anyhow::Result;
use serde_json::{Value, json};
use stage::{
    asset::AssetCache,
    camera::{CameraPreset, OutputAspect},
    editor::EditorSession,
    environment::FrameLighting,
    render::{RenderStats, SceneResources},
    scene::{Aabb, AssetId, SceneSnapshot},
};

/// 浮点数组转 JSON。
pub fn floats(values: &[f32]) -> Value {
    Value::Array(values.iter().map(|value| json!(value)).collect())
}

fn vec3(values: [f32; 3]) -> Value {
    floats(&values)
}

fn optional_text(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |text| Value::String(text.to_string()))
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, data: &[u8]) {
        for byte in data {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn u64(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }

    fn f32(&mut self, value: f32) {
        self.u64(u64::from(value.to_bits()));
    }

    fn text(&mut self, value: &str) {
        self.u64(value.len() as u64);
        self.bytes(value.as_bytes());
    }
}

/// 场景快照的结构指纹：对象 ID/名称/资产/父级/可见/锁定、世界矩阵与包围盒、资产引用计数。
pub fn snapshot_fingerprint(snapshot: &SceneSnapshot) -> String {
    let mut hash = Fnv::new();
    hash.u64(snapshot.instances.len() as u64);
    for instance in &snapshot.instances {
        hash.text(instance.id.as_str());
        hash.text(&instance.name);
        match &instance.asset {
            Some(asset) => {
                hash.u64(1);
                hash.text(asset.as_str());
            }
            None => hash.u64(0),
        }
        match &instance.parent {
            Some(parent) => {
                hash.u64(1);
                hash.text(parent.as_str());
            }
            None => hash.u64(0),
        }
        hash.u64(u64::from(instance.visible));
        hash.u64(u64::from(instance.locked));
        for value in instance.world.to_cols_array() {
            hash.f32(value);
        }
        for value in instance.world_bounds.min.to_array().into_iter().chain(instance.world_bounds.max.to_array()) {
            hash.f32(value);
        }
    }
    hash_aabb(&mut hash, &snapshot.bounds);
    hash.u64(snapshot.asset_refcounts.len() as u64);
    for (asset, count) in &snapshot.asset_refcounts {
        hash.text(asset.as_str());
        hash.u64(*count as u64);
    }
    format!("{:016x}", hash.0)
}

fn hash_aabb(hash: &mut Fnv, bounds: &Aabb) {
    for value in bounds.min.to_array().into_iter().chain(bounds.max.to_array()) {
        hash.f32(value);
    }
}

/// 包围盒 JSON。
pub fn bounds_json(bounds: &Aabb) -> Value {
    json!({
        "min": vec3(bounds.min.to_array()),
        "max": vec3(bounds.max.to_array()),
    })
}

/// 对象清单 JSON：每个存活实例的 ID、资产引用、父级、可见性与世界矩阵。
pub fn objects_json(snapshot: &SceneSnapshot) -> Value {
    Value::Array(
        snapshot
            .instances
            .iter()
            .map(|instance| {
                json!({
                    "id": instance.id.as_str(),
                    "name": instance.name,
                    "asset": optional_text(instance.asset.as_ref().map(AssetId::as_str)),
                    "parent": optional_text(instance.parent.as_ref().map(|id| id.as_str())),
                    "visible": instance.visible,
                    "locked": instance.locked,
                    "world": floats(&instance.world.to_cols_array()),
                    "bounds_min": vec3(instance.world_bounds.min.to_array()),
                    "bounds_max": vec3(instance.world_bounds.max.to_array()),
                })
            })
            .collect(),
    )
}

/// 资产引用清单：路径、缓存计数、对象引用、GPU 登记与共享物理上传关系。
pub fn asset_refs_json(
    session: &EditorSession,
    cache: &AssetCache,
    resources: &SceneResources,
    snapshot: &SceneSnapshot,
) -> Value {
    let ids = session.asset_ids();
    let loaded: Vec<_> = ids.iter().map(|id| resources.get(id)).collect();
    Value::Array(
        ids.iter()
            .enumerate()
            .map(|(index, id)| {
                let entry = session.asset(id);
                let path = entry.and_then(|entry| entry.path.as_deref());
                let (requests, decodes, failures) = path.map_or((0, 0, 0), |path| {
                    (
                        cache.request_count(path),
                        cache.decode_count(path),
                        cache.failure_count(path),
                    )
                });
                let referenced_by: Vec<Value> = snapshot
                    .instances
                    .iter()
                    .filter(|instance| instance.asset.as_ref() == Some(id))
                    .map(|instance| Value::String(instance.id.as_str().to_string()))
                    .collect();
                let shared_with: Vec<Value> = loaded
                    .iter()
                    .enumerate()
                    .filter_map(|(other_index, other)| {
                        if other_index == index {
                            return None;
                        }
                        let own = loaded[index]?;
                        let other = (*other)?;
                        own.shares_allocation_with(other)
                            .then(|| Value::String(ids[other_index].as_str().to_string()))
                    })
                    .collect();
                json!({
                    "id": id.as_str(),
                    "path": entry.and_then(|entry| entry.path.as_ref()).map(|path| path.display().to_string()),
                    "relative_path": entry.and_then(|entry| entry.relative_path.as_ref()).map(|path| path.display().to_string()),
                    "missing": entry.and_then(|entry| entry.missing.clone()),
                    "request_count": requests,
                    "decode_count": decodes,
                    "failure_count": failures,
                    "referenced_by": referenced_by,
                    "gpu_registered": loaded[index].is_some(),
                    "shared_gpu_allocation_with": shared_with,
                })
            })
            .collect(),
    )
}

/// 陈旧资源核对：GPU 登记必须与当前会话资产集合一致。
pub fn stale_checks_json(session: &EditorSession, resources: &SceneResources) -> Value {
    let scene_ids: BTreeSet<AssetId> = session.asset_ids().into_iter().collect();
    let gpu_ids: BTreeSet<AssetId> = resources.asset_ids().into_iter().collect();
    let gpu_not_in_scene: Vec<String> = gpu_ids
        .difference(&scene_ids)
        .map(|id| id.as_str().to_string())
        .collect();
    let missing_in_gpu: Vec<String> = scene_ids
        .difference(&gpu_ids)
        .map(|id| id.as_str().to_string())
        .collect();
    json!({
        "gpu_asset_ids_not_in_scene": gpu_not_in_scene,
        "scene_asset_ids_missing_in_gpu": missing_in_gpu,
        "environment_texture_count": resources.environment_count(),
        "clean": gpu_not_in_scene.is_empty() && missing_in_gpu.is_empty(),
    })
}

fn preset_json(preset: &CameraPreset) -> Value {
    json!({
        "id": preset.id,
        "position": vec3(preset.position),
        "target": vec3(preset.target),
        "rotation": preset.rotation.map(|values| floats(&values)),
        "fov_y": preset.fov_y,
        "near": preset.near,
        "far": preset.far,
        "aspect": preset.aspect.map(OutputAspect::as_str),
        "mode": preset.mode.as_str(),
        "target_object": preset.target_object,
        "transition_secs": preset.transition_secs,
    })
}

/// 当前相机、机位表与默认机位。
pub fn camera_json(session: &EditorSession) -> Value {
    let camera = session.camera();
    let presets: Vec<Value> = session.camera_presets().iter().map(preset_json).collect();
    let config = session.camera_config().ok();
    let default_preset = config
        .as_ref()
        .and_then(|config| config.default_preset())
        .map(preset_json);
    json!({
        "active_id": optional_text(session.active_camera()),
        "default_id": optional_text(session.default_camera_id().as_deref()),
        "default_preset": default_preset,
        "observe_mode": session.observe_mode().as_str(),
        "target_object": optional_text(session.target_object()),
        "warning": optional_text(session.camera_warning()),
        "output_aspect": session.output_aspect().map(OutputAspect::as_str),
        "viewport": [session.viewport_size().0, session.viewport_size().1],
        "position": vec3(camera.position.to_array()),
        "target": vec3(camera.target.to_array()),
        "up": vec3(camera.up.to_array()),
        "fov_y_degrees": camera.fov_y_degrees,
        "aspect": camera.aspect,
        "near": camera.near,
        "far": camera.far,
        "view_projection": floats(&camera.view_projection().to_cols_array()),
        "has_transition": session.has_transition(),
        "transition_progress": session.transition_progress(),
        "transition_target": optional_text(session.transition_target()),
        "presets": presets,
    })
}

/// 灯光与环境：配置摘要、未解释项、时间来源；有求值结果时附带实际帧灯光。
pub fn lighting_json(session: &EditorSession, resolved: Option<&FrameLighting>) -> Value {
    let config = session.lighting_config();
    let daylight = config.environment.as_ref().and_then(|env| env.daylight).map(|desc| {
        json!({"enabled": desc.enabled, "preset": desc.preset.as_str()})
    });
    let ignored: Vec<Value> = config
        .ignored
        .iter()
        .map(|entry| json!({"index": entry.index, "reason": entry.reason}))
        .collect();
    let frame = resolved.map(|frame| {
        let lights: Vec<Value> = frame
            .lights
            .iter()
            .map(|light| {
                json!({
                    "id": light.id,
                    "kind": light.kind.as_str(),
                    "enabled": light.enabled,
                    "cast_shadow": light.cast_shadow,
                    "intensity": light.intensity,
                    "color": floats(&light.color),
                    "position": vec3(light.position),
                    "direction": vec3(light.direction),
                    "range": light.range,
                })
            })
            .collect();
        let eval = frame.daylight.as_ref().map(|eval| {
            json!({
                "preset": eval.preset.as_str(),
                "time": eval.time.format(),
                "intensity": eval.intensity,
                "kelvin": eval.kelvin,
                "color": floats(&eval.color),
                "direction": vec3(eval.direction),
                "elevation_deg": eval.elevation_deg,
            })
        });
        json!({
            "manual_light_count": frame.manual_lights().len(),
            "total_light_count": frame.lights.len(),
            "lights": lights,
            "exposure": frame.exposure,
            "tonemap": frame.tonemap.as_str(),
            "background_enabled": frame.background.enabled,
            "lighting_enabled": frame.lighting.enabled,
            "environment_image": frame.image.is_some(),
            "daylight_eval": eval,
            "max_lights": frame.max_lights,
        })
    });
    let time_sample = session.effective_time_sample();
    let time_source = match session.effective_time_source() {
        stage::editor::TimeSource::Fixed => "fixed",
        stage::editor::TimeSource::Host => "host",
        stage::editor::TimeSource::Unset => "unset",
    };
    json!({
        "lit": config.is_lit(),
        "summary": config.summary(),
        "configured_lights": config.lights.len(),
        "configured_daylight": daylight,
        "ignored": ignored,
        "time_source": time_source,
        "time_sample": time_sample.map(|sample| sample.format()),
        "resolved": frame,
    })
}

/// GPU 资源统计与登记状态。
pub fn gpu_json(resources: &SceneResources) -> Value {
    let stats = resources.gpu_stats();
    json!({
        "logical_assets": stats.logical_assets,
        "physical_assets": stats.physical_assets,
        "vertex_buffers": stats.vertex_buffers,
        "index_buffers": stats.index_buffers,
        "textures": stats.textures,
        "vertices": stats.vertices,
        "indices": stats.indices,
        "texture_bytes": stats.texture_bytes,
        "registered_asset_ids": resources.asset_ids().iter().map(|id| Value::String(id.as_str().to_string())).collect::<Vec<_>>(),
        "environment_texture_count": resources.environment_count(),
    })
}

/// 绘制计数 JSON（含光照路径计数）。
pub fn render_stats_json(stats: &RenderStats) -> Value {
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

/// 场景状态快照：文档路径、对象、资产引用、相机、灯光配置、GPU 与陈旧资源核对。
pub fn scene_state_json(
    session: &EditorSession,
    cache: &AssetCache,
    resources: &SceneResources,
    resolved_lighting: Option<&FrameLighting>,
) -> Result<Value> {
    let snapshot = session.snapshot()?;
    let refcounts: serde_json::Map<String, Value> = snapshot
        .asset_refcounts
        .iter()
        .map(|(asset, count)| (asset.as_str().to_string(), json!(*count)))
        .collect();
    Ok(json!({
        "document_path": session.document_path().map(|path| path.display().to_string()),
        "object_count": snapshot.instances.len(),
        "visible_count": snapshot.instances.iter().filter(|instance| instance.visible).count(),
        "snapshot_fingerprint": snapshot_fingerprint(&snapshot),
        "bounds": bounds_json(&snapshot.bounds),
        "asset_ref_counts": Value::Object(refcounts),
        "objects": objects_json(&snapshot),
        "asset_refs": asset_refs_json(session, cache, resources, &snapshot),
        "camera": camera_json(session),
        "lighting": lighting_json(session, resolved_lighting),
        "gpu": gpu_json(resources),
        "stale": stale_checks_json(session, resources),
    }))
}
