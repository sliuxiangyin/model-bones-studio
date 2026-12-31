//! 会话：场景、资产、选择、历史、镜头与命令分发。
//!
//! `apply` 是唯一改变模型的入口：先做权限检查，再校验命令，最后一次性应用。
//! 校验失败时不触碰场景、选择与历史。命令实现按职责分在 `structure`、
//! `transform` 与 `view` 三个子模块，本文件只保留状态、访问器与分发。

mod avoidance;
mod camera;
mod lighting;
mod project;
mod snap;
mod structure;
mod time;
mod transform;
mod view;

pub use avoidance::{CameraRouteAction, CameraRouteReport, CameraRouteStatus};
pub use time::TimeSource;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Result, anyhow, bail, ensure};

use crate::{
    asset::AssetData,
    camera::{Camera, CameraMode, OutputAspect, default_view_direction, frame_bounds},
    environment::LocalTimeSample,
    scene::{Aabb, AssetId, InstanceId, Scene, SceneSnapshot},
    spatial::{PickHit, Ray, SpatialIndex, viewport_ray},
};

use super::{
    command::{Command, CommandKind},
    hierarchy::{HierarchyRow, rows},
    history::{History, HistoryEntry},
    permission::{self, Mode},
    scene_file::AuthorConfig,
    transform_tool::DragState,
};

/// 已登记资产：来源路径、场景相对路径、CPU 数据与缺失原因。
#[derive(Debug, Clone, PartialEq)]
pub struct AssetEntry {
    /// 宿主加载与展示用的路径；脚本/命令行直接导入时来自参数。
    pub path: Option<PathBuf>,
    /// 场景文档中的相对路径；打开的场景资产保留原相对路径。
    pub relative_path: Option<PathBuf>,
    pub data: Arc<AssetData>,
    /// 缺失资产占位的原因；正常资产为 None。
    pub missing: Option<String>,
}

/// 一次命令的实际效果，供测试与报告核对。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandEffect {
    /// 模型或镜头是否被改动。
    pub model_changed: bool,
    /// 是否压入了一条历史。
    pub history_pushed: bool,
}

/// 命令既没有改动模型也没有压入历史时的返回值。
pub(super) const UNCHANGED: CommandEffect = CommandEffect {
    model_changed: false,
    history_pushed: false,
};

/// 编辑会话。
pub struct EditorSession {
    mode: Mode,
    scene: Scene,
    assets: BTreeMap<AssetId, AssetEntry>,
    selection: Vec<InstanceId>,
    history: History,
    drag: Option<DragState>,
    /// 拖动开始时的选择，确认时作为历史条目的前置选择。
    drag_selection: Vec<InstanceId>,
    /// 本条命令执行前的选择，`commit` 记录历史时取用。
    pending_selection: Vec<InstanceId>,
    /// 本条命令执行前的资产表，`commit` 记录历史时取用。
    pending_assets: BTreeMap<AssetId, AssetEntry>,
    /// 本条命令执行前的作者配置，`commit` 记录历史时取用。
    pending_author: AuthorConfig,
    /// 脚本与测试用的完整快照基线，按名字保存。
    baselines: BTreeMap<String, SceneSnapshot>,
    camera: Camera,
    /// 当前场景文档路径；脚本直接导入资产时为空，打开或保存后设置。
    document_path: Option<PathBuf>,
    /// 作者配置（灯光、环境、机位与默认机位）。
    author: AuthorConfig,
    /// 当前视口尺寸（物理像素）；0 表示尚未布局。
    viewport_size: (u32, u32),
    /// 运行时输出画幅；None 表示跟随窗口比例（旧场景兼容）。
    camera_output_aspect: Option<OutputAspect>,
    /// 运行时观察模式；不写入作者配置。
    observe_mode: CameraMode,
    /// 当前关联的机位 ID（打开默认机位或切换后设置）。
    active_camera: Option<String>,
    /// 目标观察的实例引用；作者预设的 target_object 也可在此沿用。
    target_object: Option<String>,
    /// 目标丢失等机位提示；保留最后有效姿态时写入。
    camera_warning: Option<String>,
    /// 当前相机是否有显式保存的裁剪范围；有则视图运动不自动覆盖。
    explicit_clip: bool,
    /// 进行中的机位过渡。
    transition: Option<camera::CameraTransition>,
    /// 空间查询版本：成功改动模型或载入场景后递增，旧索引因此失效。
    spatial_revision: u64,
    /// 最近一次摆放贴合报告（含无命中结果）。
    last_snap: Option<crate::spatial::SnapReport>,
    /// 最近一次机位路径查询或切换的报告。
    last_camera_route: Option<avoidance::CameraRouteReport>,
    /// 最近一次宿主本地时间样本；瞬态，不写入作者配置或历史。
    host_time: Option<LocalTimeSample>,
    /// 开发固定时刻；仅编辑模式有效，切运行或打开场景会清除，不持久化。
    fixed_time: Option<LocalTimeSample>,
}

impl EditorSession {
    pub fn new(mode: Mode) -> Self {
        Self {
            mode,
            scene: Scene::new(),
            assets: BTreeMap::new(),
            selection: Vec::new(),
            history: History::new(),
            drag: None,
            drag_selection: Vec::new(),
            pending_selection: Vec::new(),
            pending_assets: BTreeMap::new(),
            pending_author: AuthorConfig::default(),
            baselines: BTreeMap::new(),
            camera: frame_bounds(&Aabb::empty(), 16.0 / 9.0, 45.0, default_view_direction()),
            document_path: None,
            author: AuthorConfig::default(),
            viewport_size: (0, 0),
            camera_output_aspect: None,
            observe_mode: CameraMode::Free,
            active_camera: None,
            target_object: None,
            camera_warning: None,
            explicit_clip: false,
            transition: None,
            spatial_revision: 0,
            last_snap: None,
            last_camera_route: None,
            host_time: None,
            fixed_time: None,
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// 切换模式：进行中的拖动先取消，避免把预览带进另一种模式；
    /// 进入运行模式时清除开发固定时刻，确保运行始终取宿主现实时间。
    pub fn set_mode(&mut self, mode: Mode) {
        if let Some(drag) = self.drag.take() {
            self.scene = drag.before;
        }
        if mode == Mode::Run {
            self.clear_fixed_time();
        }
        self.mode = mode;
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn snapshot(&self) -> Result<SceneSnapshot> {
        self.scene.snapshot()
    }

    pub fn selection(&self) -> &[InstanceId] {
        &self.selection
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn drag(&self) -> Option<&DragState> {
        self.drag.as_ref()
    }

    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    pub fn document_path(&self) -> Option<&Path> {
        self.document_path.as_deref()
    }

    pub fn author(&self) -> &AuthorConfig {
        &self.author
    }

    /// 当前作者配置的解释结果：已解释的灯光与环境，以及未解释条目的原因。
    pub fn lighting_config(&self) -> crate::scene::LightingConfig {
        crate::scene::interpret(&self.author.lights, &self.author.environment)
    }

    pub fn asset(&self, id: &AssetId) -> Option<&AssetEntry> {
        self.assets.get(id)
    }

    pub fn asset_ids(&self) -> Vec<AssetId> {
        self.assets.keys().cloned().collect()
    }

    pub fn hierarchy(&self) -> Vec<HierarchyRow> {
        rows(&self.scene, &self.selection)
    }

    /// 视口尺寸变化：固定输出画幅时保持画幅宽高比，窗口比例只影响跟随窗口模式。
    pub fn set_viewport(&mut self, width: u32, height: u32) -> Result<()> {
        ensure!(width > 0 && height > 0, "视口尺寸必须大于 0");
        self.viewport_size = (width, height);
        let aspect = match self.camera_output_aspect {
            Some(aspect) => aspect.ratio(),
            None => width as f32 / height as f32,
        };
        let mut camera = self.camera;
        camera.aspect = aspect;
        camera.validate()?;
        self.camera = camera;
        Ok(())
    }

    /// 空间查询版本号；成功编辑模型或载入场景后递增。
    pub fn spatial_revision(&self) -> u64 {
        self.spatial_revision
    }

    /// 用当前快照与资产构建世界空间索引，带当前版本号。
    pub fn spatial_index(&self) -> Result<SpatialIndex> {
        let snapshot = self.scene.snapshot()?;
        let revision = self.spatial_revision;
        let geometry =
            |asset: &AssetId| self.assets.get(asset).map(|entry| Arc::clone(&entry.data));
        Ok(SpatialIndex::build(&snapshot, revision, &geometry))
    }

    /// 使用已有空间索引查询；版本过期时明确拒绝，避免移动后沿用旧结果。
    pub fn pick_with_index(&self, index: &SpatialIndex, ray: &Ray) -> Result<Option<PickHit>> {
        ensure!(
            index.is_current(self.spatial_revision),
            "空间索引已失效：索引版本 {}，当前版本 {}，请重新构建后再查询",
            index.revision(),
            self.spatial_revision
        );
        Ok(index.pick(ray))
    }

    /// 最近一次摆放贴合报告；尚未执行贴合时为 None。
    pub fn last_snap(&self) -> Option<&crate::spatial::SnapReport> {
        self.last_snap.as_ref()
    }

    /// 最近一次机位路径查询或切换报告。
    pub fn last_camera_route(&self) -> Option<&avoidance::CameraRouteReport> {
        self.last_camera_route.as_ref()
    }

    /// 屏幕点拾取：坐标以视口像素为准，面板偏移与 DPI 由宿主先换算。
    pub fn pick(&self, x: f32, y: f32, width: f32, height: f32) -> Result<Option<PickHit>> {
        let index = self.spatial_index()?;
        let (rect_x, rect_y, rect_w, rect_h) = match self.camera_output_aspect {
            Some(aspect) if width > 0.0 && height > 0.0 => {
                let rect = crate::camera::PixelRect::fit_aspect(
                    width.round().max(1.0) as u32,
                    height.round().max(1.0) as u32,
                    aspect,
                );
                if x < 0.0
                    || y < 0.0
                    || x >= rect.x as f32 + rect.width as f32
                    || y >= rect.y as f32 + rect.height as f32
                    || x < rect.x as f32
                    || y < rect.y as f32
                {
                    return Ok(None);
                }
                (
                    rect.x as f32,
                    rect.y as f32,
                    rect.width as f32,
                    rect.height as f32,
                )
            }
            _ => (0.0, 0.0, width, height),
        };
        let ray = viewport_ray(&self.camera, x - rect_x, y - rect_y, rect_w, rect_h)?;
        Ok(index.pick(&ray))
    }

    /// 执行一条命令：先查权限，再按命令分发到对应子模块。
    pub fn apply(&mut self, command: Command) -> Result<CommandEffect> {
        self.pending_selection = self.selection.clone();
        self.pending_assets = self.assets.clone();
        self.pending_author = self.author.clone();
        let kind = command.kind();
        permission::check(self.mode, kind, command.name())?;
        if kind == CommandKind::Edit && self.drag.is_some() && !Self::continues_drag(&command) {
            bail!("拖动进行中，请先确认或取消再执行「{}」", command.name());
        }
        if kind == CommandKind::Load && self.drag.is_some() {
            bail!("拖动进行中，请先确认或取消再执行「{}」", command.name());
        }
        let sync_camera_after_edit = kind == CommandKind::Edit;
        let outcome = match command {
            Command::ImportAsset { id, path, data } => self.import_asset(id, path, data),
            Command::CreateInstance {
                id,
                name,
                asset,
                parent,
                transform,
            } => self.create_instance(id, name, Some(asset), parent, transform, "创建实例"),
            Command::CreateGroup {
                id,
                name,
                parent,
                transform,
            } => self.create_instance(id, name, None, parent, transform, "创建分组"),
            Command::SetTransform { id, transform } => self.set_transform(id, transform),
            Command::SetParent { id, parent } => self.set_parent(id, parent),
            Command::Group { id, name, members } => self.group(id, name, members),
            Command::Duplicate { source, id } => self.duplicate(source, id),
            Command::SetVisible { id, visible } => self.set_visible(id, visible),
            Command::SetLocked { id, locked } => self.set_locked(id, locked),
            Command::SetName { id, name } => self.set_name(id, name),
            Command::ReplaceAsset { id, asset } => self.replace_asset(id, asset),
            Command::AddLight { light } => self.add_light(light),
            Command::SetLight { id, light } => self.set_light(id, light),
            Command::RemoveLight { id } => self.remove_light(id),
            Command::SetEnvironment { environment } => self.set_environment(environment),
            Command::AddCamera { preset } => self.add_camera(preset),
            Command::SetCamera { preset } => self.update_camera(preset),
            Command::RemoveCamera { id } => self.remove_camera(id),
            Command::SetDefaultCamera { id } => self.set_default_camera(id),
            Command::OpenScene { contents } => self.open_scene(*contents),
            Command::SaveScene { path } => self.save_scene(path),
            Command::RelinkAsset {
                id,
                path,
                relative_path,
                data,
            } => self.relink_asset(id, path, relative_path, data),
            Command::Delete { id } => self.delete(id),
            Command::Undo => self.undo(),
            Command::Redo => self.redo(),
            Command::BeginTransform { id, kind, space } => self.begin_transform(id, kind, space),
            Command::PreviewTransform { delta } => self.preview_transform(delta),
            Command::CommitTransform => self.commit_transform(),
            Command::CancelTransform => self.cancel_transform(),
            Command::SnapToSupport { id } => self.snap_to_support(id),
            Command::Select { ids } => self.select(ids),
            Command::ClearSelection => self.clear_selection(),
            Command::ViewSetCamera { position, target } => self.set_camera(position, target),
            Command::ViewOrbit {
                yaw_degrees,
                pitch_degrees,
            } => self.orbit(yaw_degrees, pitch_degrees),
            Command::ViewFrame => self.view_frame(),
            Command::ViewSwitchCamera {
                id,
                transition_secs,
            } => self.switch_camera(id, transition_secs),
            Command::ViewProbeCameraPath {
                id,
                transition_secs,
            } => self.probe_camera_path(id, transition_secs),
            Command::ViewAdvanceTransition { delta_secs } => self.advance_transition(delta_secs),
            Command::ViewSetObserveMode {
                mode,
                target_object,
            } => self.set_observe_mode(mode, target_object),
            Command::ViewSetOutputAspect { aspect } => self.set_output_aspect(aspect),
            Command::ViewFly { forward, right, up } => self.fly(forward, right, up),
            Command::ViewLook {
                yaw_degrees,
                pitch_degrees,
            } => self.look(yaw_degrees, pitch_degrees),
            Command::ViewSetFixedTime { time } => self.set_fixed_time(time),
        };
        if let Ok(effect) = &outcome
            && effect.model_changed
            && matches!(kind, CommandKind::Edit | CommandKind::Load)
        {
            // 任何成功的模型/文档变更都让旧空间查询失效，撤销与重做也不回退版本。
            self.spatial_revision += 1;
        }
        if outcome.is_ok() && sync_camera_after_edit {
            self.sync_camera_runtime_after_edit();
        }
        outcome
    }

    /// 拖动事务内的后续命令：预览、确认与取消。
    fn continues_drag(command: &Command) -> bool {
        matches!(
            command,
            Command::PreviewTransform { .. } | Command::CommitTransform | Command::CancelTransform
        )
    }

    /// 记录一条历史：整场前后快照、前后资产表与前后选择。
    pub(super) fn commit(&mut self, label: &str, before: Scene) -> CommandEffect {
        let after = self.scene.clone();
        let selection_before = std::mem::take(&mut self.pending_selection);
        let assets_before = std::mem::take(&mut self.pending_assets);
        let author_before = std::mem::take(&mut self.pending_author);
        self.history.record(HistoryEntry {
            label: label.to_string(),
            before,
            after,
            assets_before,
            assets_after: self.assets.clone(),
            selection_before,
            selection_after: self.selection.clone(),
            author_before,
            author_after: self.author.clone(),
        });
        CommandEffect {
            model_changed: true,
            history_pushed: true,
        }
    }

    /// 保存一份完整快照基线（实例、世界矩阵、包围盒与资产引用计数）。
    pub fn capture_baseline(&mut self, name: &str) -> Result<()> {
        let snapshot = self.snapshot()?;
        self.baselines.insert(name.to_string(), snapshot);
        Ok(())
    }

    /// 断言当前完整快照与命名基线逐项相等；任何差异都算失败。
    pub fn assert_baseline(&self, name: &str) -> Result<String> {
        let baseline = self
            .baselines
            .get(name)
            .ok_or_else(|| anyhow!("没有名为 {name} 的快照基线"))?;
        let current = self.snapshot()?;
        ensure!(
            current == *baseline,
            "当前快照与基线 {name} 不一致：\n当前 {current:?}\n基线 {baseline:?}"
        );
        Ok(format!(
            "完整快照与基线 {name} 相符（{} 个实例）",
            current.instances.len()
        ))
    }

    /// 实例自身或祖先锁定时禁止修改。
    pub(super) fn ensure_unlocked(&self, id: &InstanceId) -> Result<()> {
        ensure!(
            self.scene.instance(id).is_some(),
            "实例 {} 不存在",
            id.as_str()
        );
        ensure!(
            !self.scene.effective_locked(id),
            "实例 {} 或其祖先已锁定，禁止修改",
            id.as_str()
        );
        Ok(())
    }

    /// 改锁定状态只要求祖先未锁定，允许解除自身锁定。
    pub(super) fn ensure_ancestors_unlocked(&self, id: &InstanceId) -> Result<()> {
        ensure!(
            self.scene.instance(id).is_some(),
            "实例 {} 不存在",
            id.as_str()
        );
        let locked = self
            .scene
            .ancestors(id)
            .iter()
            .any(|ancestor| self.scene.effective_locked(ancestor));
        ensure!(
            !locked,
            "实例 {} 的祖先已锁定，禁止修改锁定状态",
            id.as_str()
        );
        Ok(())
    }
}
