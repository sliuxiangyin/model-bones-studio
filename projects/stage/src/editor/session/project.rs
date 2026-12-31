//! 场景文件相关会话命令：打开场景、保存前校验与资产重新关联。

use std::{
    collections::BTreeMap,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use anyhow::{Result, anyhow, ensure};

use crate::{
    asset::AssetData,
    camera::{
        CameraMode, camera_from_preset, default_view_direction, frame_bounds, interpret_cameras,
        validate_camera_preset,
    },
    editor::{History, scene_file::SceneContents},
    scene::AssetId,
};

use super::{AssetEntry, CommandEffect, EditorSession, UNCHANGED};

impl EditorSession {
    /// 打开场景：内容已由宿主校验，这里再检查与场景登记一致后一次性替换。
    pub(super) fn open_scene(&mut self, contents: SceneContents) -> Result<CommandEffect> {
        let assets = validate_open_contents(&contents)?;
        let bounds = contents.scene.bounds();
        let previous_aspect = self.camera.aspect;
        let viewport_aspect = if self.viewport_size.0 > 0 && self.viewport_size.1 > 0 {
            self.viewport_size.0 as f32 / self.viewport_size.1 as f32
        } else {
            previous_aspect
        };
        let config = interpret_cameras(&contents.author.cameras, &contents.author.default_camera)
            .map_err(|error| anyhow!("场景机位配置无效：{error:#}"))?;
        let default_preset = config
            .default_preset()
            .cloned()
            .or_else(|| contents.default_camera.clone());
        let (camera, output_aspect, active_camera, observe_mode, target_object, explicit_clip) =
            match default_preset {
                Some(preset) => {
                    validate_camera_preset(&preset)?;
                    let aspect = preset
                        .aspect
                        .map(|aspect| aspect.ratio())
                        .unwrap_or(viewport_aspect);
                    let camera = camera_from_preset(&preset, aspect)?;
                    let explicit_clip = preset.near.is_some() && preset.far.is_some();
                    (
                        camera,
                        preset.aspect,
                        Some(preset.id.clone()),
                        preset.mode,
                        preset.target_object.clone(),
                        explicit_clip,
                    )
                }
                None => (
                    frame_bounds(
                        &bounds,
                        viewport_aspect,
                        self.camera.fov_y_degrees,
                        default_view_direction(),
                    ),
                    None,
                    None,
                    CameraMode::Free,
                    None,
                    false,
                ),
            };
        camera.validate()?;
        self.scene = contents.scene;
        self.assets = assets;
        self.selection.clear();
        self.history = History::new();
        self.baselines.clear();
        self.clear_fixed_time();
        self.drag = None;
        self.drag_selection.clear();
        self.pending_selection.clear();
        self.pending_assets.clear();
        self.pending_author = crate::editor::AuthorConfig::default();
        self.document_path = Some(contents.document_path);
        self.author = contents.author;
        self.camera = camera;
        self.camera_output_aspect = output_aspect;
        self.active_camera = active_camera;
        self.observe_mode = observe_mode;
        self.target_object = target_object;
        self.camera_warning = None;
        self.explicit_clip = explicit_clip;
        self.transition = None;
        if !explicit_clip {
            self.refresh_depth();
        }
        if self.observe_mode == CameraMode::Target {
            self.refresh_target_observation();
        }
        self.camera.validate()?;
        Ok(CommandEffect {
            model_changed: true,
            history_pushed: false,
        })
    }

    /// 保存前校验：权限已在 apply 入口检查，这里只确认文档路径与内存一致性。
    pub(super) fn save_scene(&mut self, path: Option<PathBuf>) -> Result<CommandEffect> {
        let target = path
            .as_deref()
            .or(self.document_path.as_deref())
            .ok_or_else(|| anyhow!("当前会话没有场景文档路径，无法保存场景；请提供保存路径"))?;
        ensure!(!target.as_os_str().is_empty(), "保存路径不能为空");
        ensure!(
            target.file_name().is_some_and(|name| !name.is_empty()),
            "保存路径缺少文件名：{}",
            target.display()
        );
        self.scene.validate()?;
        let order = self.scene.asset_order();
        ensure!(
            order.len() == self.assets.len(),
            "资产表与场景登记不一致：场景 {} 个，资产表 {} 个",
            order.len(),
            self.assets.len()
        );
        for id in order {
            ensure!(
                self.assets.contains_key(id),
                "资产表缺少场景登记的资产 {}",
                id.as_str()
            );
        }
        Ok(UNCHANGED)
    }

    /// 重新关联资产：路径与数据更新，实例位置、ID、选择保持不变，记一条历史。
    pub(super) fn relink_asset(
        &mut self,
        id: AssetId,
        path: PathBuf,
        relative_path: PathBuf,
        data: Arc<AssetData>,
    ) -> Result<CommandEffect> {
        ensure!(
            self.assets.contains_key(&id),
            "资产 {} 不存在，无法重新关联",
            id.as_str()
        );
        ensure!(
            self.scene.asset_local_bounds(&id).is_some(),
            "资产 {} 未在场景登记，无法重新关联",
            id.as_str()
        );
        ensure!(
            !path.as_os_str().is_empty(),
            "资产 {} 的重新关联路径不能为空",
            id.as_str()
        );
        ensure!(
            !relative_path.as_os_str().is_empty() && !relative_path.is_absolute(),
            "资产 {} 的重新关联相对路径无效：{}",
            id.as_str(),
            relative_path.display()
        );
        ensure!(
            relative_path
                .components()
                .all(|component| matches!(component, Component::Normal(_))),
            "资产 {} 的重新关联相对路径必须只含普通路径段：{}",
            id.as_str(),
            relative_path.display()
        );
        ensure!(
            data.bounds.is_empty() || (data.bounds.min.is_finite() && data.bounds.max.is_finite()),
            "资产 {} 的包围盒含非有限值",
            id.as_str()
        );
        let before = self.scene.clone();
        self.scene.replace_asset(&id, data.bounds)?;
        self.assets.insert(
            id,
            AssetEntry {
                path: Some(path),
                relative_path: Some(relative_path),
                data,
                missing: None,
            },
        );
        Ok(self.commit("重新关联资产", before))
    }

    /// 保存成功后由宿主持久化文档路径与资产相对路径（不触碰模型与历史）。
    pub fn mark_saved(&mut self, path: &Path, relative_paths: &[(AssetId, PathBuf)]) {
        self.document_path = Some(path.to_path_buf());
        for (id, relative) in relative_paths {
            if let Some(entry) = self.assets.get_mut(id) {
                entry.relative_path = Some(relative.clone());
            }
        }
    }

    /// 保存成功后同步实际写盘的作者环境（另存为可能重算 HDRI 相对路径；不触碰历史）。
    pub fn mark_saved_environment(&mut self, environment: serde_json::Value) {
        self.author.environment = environment;
    }
}

fn validate_open_contents(contents: &SceneContents) -> Result<BTreeMap<AssetId, AssetEntry>> {
    ensure!(
        !contents.document_path.as_os_str().is_empty()
            && contents.document_path.file_name().is_some(),
        "打开场景缺少有效文档路径"
    );
    contents.scene.validate()?;
    let order = contents.scene.asset_order();
    ensure!(
        order.len() == contents.assets.len(),
        "打开场景的资产数量与场景登记不一致：{} != {}",
        contents.assets.len(),
        order.len()
    );
    let mut map = BTreeMap::new();
    for record in &contents.assets {
        ensure!(
            !map.contains_key(&record.id),
            "打开场景的资产 ID 重复：{}",
            record.id.as_str()
        );
        ensure!(
            order.contains(&record.id),
            "打开场景的资产 {} 未在场景登记",
            record.id.as_str()
        );
        ensure!(
            !record.path.as_os_str().is_empty(),
            "打开场景的资产 {} 缺少解析路径",
            record.id.as_str()
        );
        ensure!(
            !record.relative_path.as_os_str().is_empty()
                && !record.relative_path.is_absolute()
                && record
                    .relative_path
                    .components()
                    .all(|component| matches!(component, Component::Normal(_))),
            "打开场景的资产 {} 相对路径无效：{}",
            record.id.as_str(),
            record.relative_path.display()
        );
        ensure!(
            contents.scene.asset_local_bounds(&record.id) == Some(record.data.bounds),
            "打开场景的资产 {} 包围盒与场景登记不一致",
            record.id.as_str()
        );
        map.insert(
            record.id.clone(),
            AssetEntry {
                path: Some(record.path.clone()),
                relative_path: Some(record.relative_path.clone()),
                data: Arc::clone(&record.data),
                missing: record.missing.clone(),
            },
        );
    }
    for id in order {
        ensure!(
            map.contains_key(id),
            "打开场景缺少资产 {} 的条目",
            id.as_str()
        );
    }
    Ok(map)
}
