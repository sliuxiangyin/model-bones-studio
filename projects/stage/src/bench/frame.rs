//! 探针逐帧渲染：与 app 视口同一条路径（资产同步、光照求值、环境缓存裁剪、离屏视口绘制与阻塞读回）。

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use anyhow::{Result, bail, ensure};
use stage::{
    camera::Camera,
    editor::{EditorSession, TimeSource},
    environment::{
        FrameLighting, HdrImage, environment_needs_image, load_hdr, resolve_lighting_at,
    },
    render::{
        self, AssetSyncReport, Frame, GpuContext, RenderOptions, RenderStats, ScenePipeline,
        SceneResources,
    },
    scene::LightingConfig,
    storage::{document_root, resolve_asset_path},
};

/// 一次探针渲染请求。
pub struct FrameRequest<'a> {
    pub session: &'a EditorSession,
    /// 运镜采样时覆盖相机；None 表示使用会话当前相机。
    pub camera: Option<Camera>,
    pub size: (u32, u32),
    pub sample_count: u32,
}

/// 一帧的产物与分段耗时。
pub struct FrameOutcome {
    pub frame: Frame,
    pub stats: RenderStats,
    pub frame_hash: u64,
    /// 整次渲染调用（资产同步检查 + 光照求值 + 快照 + 绘制 + 读取）。
    pub frame_ms: f64,
    /// 资产集合同步与缺失资产上传耗时。
    pub sync_ms: f64,
    /// render_scene_in_viewport 与读回耗时。
    pub render_ms: f64,
    pub sync: AssetSyncReport,
    pub lighting: Option<FrameLighting>,
    pub warnings: Vec<String>,
    pub time_source: &'static str,
}

/// 可复用的探针渲染器：按解析路径缓存已解码环境图，与 app::GpuState 的缓存语义一致。
#[derive(Default)]
pub struct FrameRenderer {
    environment: Option<(PathBuf, Arc<HdrImage>)>,
}

impl FrameRenderer {
    pub fn new() -> Self {
        Self::default()
    }

    /// 渲染一帧并返回耗时、帧哈希、资源同步结果与光照求值。
    pub fn render(
        &mut self,
        context: &GpuContext,
        pipeline: &ScenePipeline,
        resources: &mut SceneResources,
        request: &FrameRequest<'_>,
    ) -> Result<FrameOutcome> {
        let started = Instant::now();
        let session = request.session;
        let assets: Vec<_> = session
            .asset_ids()
            .into_iter()
            .filter_map(|id| {
                let entry = session.asset(&id)?;
                Some((id, Arc::clone(&entry.data)))
            })
            .collect();
        let sync_started = Instant::now();
        let sync = resources.sync_assets(context, pipeline, &assets);
        let sync_ms = elapsed_ms(sync_started);
        if let Some((id, error)) = sync.failed.first() {
            bail!("上传资产 {} 失败：{error}", id.as_str());
        }
        let config = session.lighting_config();
        let mut warnings = Vec::new();
        let lighting = if config.is_lit() {
            let image = self.environment_image(session, &config, &mut warnings);
            let time = session.effective_time_sample();
            Some(resolve_lighting_at(&config, image, time.as_ref()))
        } else {
            None
        };
        resources.retain_environment(lighting.as_ref().and_then(|frame| frame.image.as_ref()));
        let snapshot = session.snapshot()?;
        let camera = request.camera.unwrap_or_else(|| *session.camera());
        let options = RenderOptions {
            lighting: lighting.clone(),
            sample_count: request.sample_count,
            ..RenderOptions::default()
        };
        let render_started = Instant::now();
        let (frame, stats) = render::render_scene_in_viewport(
            context,
            pipeline,
            resources,
            &snapshot,
            &camera,
            request.size.0,
            request.size.1,
            session.output_aspect(),
            &options,
        )?;
        let render_ms = elapsed_ms(render_started);
        let frame_ms = elapsed_ms(started);
        let frame_hash = crate::report::frame_hash(&frame.rgba);
        Ok(FrameOutcome {
            frame,
            stats,
            frame_hash,
            frame_ms,
            sync_ms,
            render_ms,
            sync,
            lighting,
            warnings,
            time_source: time_source_label(session.effective_time_source()),
        })
    }

    /// 取出（或解码）环境图；失败只记警告，背景与照明自动失效（与 app 相同）。
    fn environment_image(
        &mut self,
        session: &EditorSession,
        config: &LightingConfig,
        warnings: &mut Vec<String>,
    ) -> Option<Arc<HdrImage>> {
        let environment = config.environment.as_ref()?;
        if !environment_needs_image(environment) {
            return None;
        }
        let Some(relative) = environment.hdri.as_deref() else {
            warnings.push("环境启用了背景或照明，但文档里没有 HDRI 路径".to_string());
            return None;
        };
        let Some(document) = session.document_path() else {
            warnings.push(format!(
                "环境 HDRI「{relative}」需要场景文档路径才能解析，已按无环境渲染"
            ));
            return None;
        };
        let resolved = match resolve_environment_path(document, relative) {
            Ok(path) => path,
            Err(error) => {
                warnings.push(format!("环境 HDRI「{relative}」无法解析：{error:#}"));
                return None;
            }
        };
        if let Some((path, image)) = &self.environment
            && path == &resolved
        {
            return Some(Arc::clone(image));
        }
        match load_hdr(&resolved) {
            Ok(image) => {
                let image = Arc::new(image);
                self.environment = Some((resolved, Arc::clone(&image)));
                Some(image)
            }
            Err(error) => {
                warnings.push(format!("环境 HDRI「{relative}」加载失败：{error:#}"));
                None
            }
        }
    }
}

/// 环境 HDRI 的绝对路径：按文档授权根解析，越界、缺失与非文件都报错。
fn resolve_environment_path(document: &Path, relative: &str) -> Result<PathBuf> {
    let root = document_root(document)?;
    let resolution = resolve_asset_path(&root, relative)?;
    ensure!(
        resolution.exists,
        "文件不存在：{}",
        resolution.absolute.display()
    );
    Ok(resolution.absolute)
}

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// 时间来源标签：fixed / host / unset。
pub fn time_source_label(source: TimeSource) -> &'static str {
    match source {
        TimeSource::Fixed => "fixed",
        TimeSource::Host => "host",
        TimeSource::Unset => "unset",
    }
}
