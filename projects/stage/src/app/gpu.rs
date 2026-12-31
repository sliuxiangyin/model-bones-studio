//! 视口离屏渲染：持有 wgpu 上下文、管线与已上传资产，按需更新帧。
//!
//! 会话带灯光或环境配置时走光照路径：按 EditorSession::lighting_config() 求出
//! 一帧灯光参数，环境图按解析后的绝对路径缓存，同一张图只解码、预计算并上传一次。
//! 没有灯光配置的场景继续走 P1 的无光照路径，画面逐像素不变。

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use anyhow::{Result, bail};
use stage::{
    editor::EditorSession,
    environment::{
        FrameLighting, HdrImage, environment_needs_image, load_hdr, resolve_lighting_at,
    },
    render::{self, Frame, RenderOptions, RenderStats, ScenePipeline, SceneResources},
    scene::LightingConfig,
    storage::{document_root, resolve_asset_path},
};

/// 一帧渲染的分段耗时（毫秒，墙钟）：UI 同步调用渲染层时的阶段拆分。
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderTiming {
    pub total_ms: f64,
    pub asset_sync_ms: f64,
    pub lighting_ms: f64,
    pub snapshot_ms: f64,
    /// 提交绘制 + 阻塞等待 GPU 读回 + 16:9 视口合成（render_scene_in_viewport 全程）。
    pub viewport_render_ms: f64,
}

/// 渲染层句柄；只在界面线程使用。
pub struct GpuState {
    context: render::GpuContext,
    pipeline: ScenePipeline,
    resources: SceneResources,
    /// 已解码的环境图：按解析后的绝对路径缓存，复用同一个 Arc，
    /// 让 SceneResources 的环境纹理缓存命中，不重复预计算与上传。
    environment: Option<(PathBuf, Arc<HdrImage>)>,
}

impl GpuState {
    pub fn new() -> Result<Self> {
        let context = render::create_context()?;
        let pipeline = ScenePipeline::new(&context)?;
        Ok(Self {
            context,
            pipeline,
            resources: SceneResources::new(),
            environment: None,
        })
    }

    /// 同步会话的资产表：移除当前场景不再引用的逻辑资产，上传新增或换了数据的资产。
    ///
    /// 同一已解码对象只上传一次；切场景后旧场景独占的物理分配随登记移除释放。
    fn sync_assets(&mut self, session: &EditorSession) -> Vec<String> {
        let assets: Vec<_> = session
            .asset_ids()
            .into_iter()
            .filter_map(|id| {
                let entry = session.asset(&id)?;
                Some((id, Arc::clone(&entry.data)))
            })
            .collect();
        let report = self
            .resources
            .sync_assets(&self.context, &self.pipeline, &assets);
        report
            .failed
            .into_iter()
            .map(|(id, error)| format!("上传资产 {} 失败：{error}", id.as_str()))
            .collect()
    }

    /// 后端与适配器描述（用于视口测量报告）。
    pub fn info(&self) -> &render::BackendInfo {
        &self.context.info
    }

    /// 当前 GPU 资产登记表（用于视口测量报告的资源计数）。
    pub fn resources(&self) -> &SceneResources {
        &self.resources
    }

    /// 按会话快照、相机与灯光配置渲染一帧到离屏目标并读回。
    pub fn render(
        &mut self,
        session: &EditorSession,
        width: u32,
        height: u32,
    ) -> Result<(Frame, RenderStats, Vec<String>, RenderTiming)> {
        let frame_started = Instant::now();
        let sync_started = Instant::now();
        let mut warnings = self.sync_assets(session);
        let asset_sync_ms = elapsed_ms(sync_started);
        let lighting_started = Instant::now();
        let lighting = self.lighting(session, &mut warnings);
        let keep_environment = lighting.as_ref().and_then(|frame| frame.image.as_ref());
        self.resources.retain_environment(keep_environment);
        let lighting_ms = elapsed_ms(lighting_started);
        let snapshot_started = Instant::now();
        let snapshot = session.snapshot()?;
        let snapshot_ms = elapsed_ms(snapshot_started);
        let options = RenderOptions {
            lighting,
            ..RenderOptions::default()
        };
        let viewport_started = Instant::now();
        let (frame, stats) = render::render_scene_in_viewport(
            &self.context,
            &self.pipeline,
            &self.resources,
            &snapshot,
            session.camera(),
            width,
            height,
            session.output_aspect(),
            &options,
        )?;
        let viewport_render_ms = elapsed_ms(viewport_started);
        let timing = RenderTiming {
            total_ms: elapsed_ms(frame_started),
            asset_sync_ms,
            lighting_ms,
            snapshot_ms,
            viewport_render_ms,
        };
        Ok((frame, stats, warnings, timing))
    }

    /// 这一帧的灯光参数；会话没有灯光与环境配置时返回 None，保持 P1 画面。
    fn lighting(
        &mut self,
        session: &EditorSession,
        warnings: &mut Vec<String>,
    ) -> Option<FrameLighting> {
        let config = session.lighting_config();
        if !config.is_lit() {
            return None;
        }
        let image = self.environment_image(session, &config, warnings);
        let time = session.effective_time_sample();
        Some(resolve_lighting_at(&config, image, time.as_ref()))
    }

    /// 取出（或解码）环境图；失败只记警告，背景与照明自动失效。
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

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

/// 离屏 RGBA 帧转成 GPUI 图像：GPUI 的 `RenderImage` 按 BGRA 解释字节，这里换 R/B。
pub fn frame_to_render_image(frame: &Frame) -> Arc<gpui_kit::RenderImage> {
    let mut bytes = frame.rgba.clone();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buffer =
        image::RgbaImage::from_raw(frame.width, frame.height, bytes).expect("帧字节数与宽高一致");
    Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// 环境 HDRI 的绝对路径：按场景文档的授权根解析，越界、缺失与非文件都报错。
fn resolve_environment_path(document: &Path, relative: &str) -> Result<PathBuf> {
    let root = document_root(document)?;
    let resolution = resolve_asset_path(&root, relative)?;
    if !resolution.exists {
        bail!("文件不存在：{}", resolution.absolute.display());
    }
    Ok(resolution.absolute)
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;

    /// 单测运行目录：仓库 workspace/tests/stage/P4/unit 下按进程号独占，结束整目录删除。
    fn scratch(name: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("workspace")
            .join("tests")
            .join("stage")
            .join("P4")
            .join("unit")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("创建单测目录");
        root
    }

    #[test]
    fn environment_path_stays_inside_the_document_root() {
        let root = scratch("app-env");
        fs::create_dir_all(root.join("env")).unwrap();
        let document = root.join("scene.json");
        fs::write(&document, "{}").unwrap();
        fs::write(root.join("env").join("studio.hdr"), b"x").unwrap();

        let resolved = resolve_environment_path(&document, "env/studio.hdr").unwrap();
        assert!(resolved.ends_with("studio.hdr"));
        assert!(resolve_environment_path(&document, "env/missing.hdr").is_err());
        assert!(resolve_environment_path(&document, "../outside.hdr").is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
