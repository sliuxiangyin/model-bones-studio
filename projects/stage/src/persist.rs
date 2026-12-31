//! 入口装配：把编辑会话与存储层接起来，负责打开、保存与重新关联的文件读写。
//!
//! 编辑层只做命令与权限校验；存储层只做文档与路径校验；本模块先让命令通过
//! 唯一权限入口，再执行原子写盘，全部成功后才更新会话的文档路径与相对路径。

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, ensure};
use serde_json::Value;

use crate::{
    editor::{
        AssetLoader, AuthorConfig, Command, DefaultCamera, EditorSession, SceneAssetRecord,
        SceneContents, ScriptHost,
    },
    scene::{AssetId, interpret_environment},
    storage::{self, AssetDocument, ObjectDocument, SaveOutcome, SceneDocument, slash_path},
};

/// 一次成功保存的报告：原子写结果与会话同步后的路径信息。
#[derive(Debug, Clone)]
pub struct SaveReport {
    pub outcome: SaveOutcome,
    pub document_path: PathBuf,
    pub relative_paths: Vec<(AssetId, PathBuf)>,
}

/// 把保存报告写成一行可复制的摘要。
pub fn format_save_report(report: &SaveReport) -> String {
    let before = report
        .outcome
        .sha256_before
        .as_deref()
        .unwrap_or("无旧文件");
    format!(
        "已保存场景 {}：{} 字节，SHA-256 前={} 后={}，临时文件回读校验={}",
        report.outcome.target.display(),
        report.outcome.bytes,
        before,
        report.outcome.sha256_after,
        report.outcome.temp_checked
    )
}

/// 读取并装配场景内容（不触碰任何会话），返回打开命令内容与加载摘要。
pub fn load_scene_contents(
    path: &Path,
    loader: AssetLoader<'_>,
) -> Result<(Box<SceneContents>, String)> {
    let opened = storage::open_scene(path, loader)?;
    let document = opened.document_path.display().to_string();
    let asset_count = opened.assets.len();
    let missing = opened.missing_count;
    let object_count = opened.scene.instance_count();
    let default_camera: Option<DefaultCamera> = opened.default_camera;
    let records = opened
        .assets
        .into_iter()
        .map(|asset| SceneAssetRecord {
            id: asset.id,
            path: asset.resolved_path,
            relative_path: asset.relative_path,
            data: asset.data,
            missing: asset.missing,
        })
        .collect();
    let contents = SceneContents {
        document_path: opened.document_path,
        scene: opened.scene,
        assets: records,
        author: AuthorConfig {
            lights: opened.author.lights,
            environment: opened.author.environment,
            cameras: opened.author.cameras,
            default_camera: opened.author.default_camera,
        },
        default_camera,
    };
    let summary = format!(
        "已打开场景 {document}：{asset_count} 个资产（缺失占位 {missing}），{object_count} 个对象，选择与历史已清空"
    );
    Ok((Box::new(contents), summary))
}

/// 打开场景文件：存储层完成解析与资产加载后，经打开命令一次性替换会话。
pub fn open_scene_file(
    session: &mut EditorSession,
    path: &Path,
    loader: AssetLoader<'_>,
) -> Result<String> {
    let (contents, summary) = load_scene_contents(path, loader)?;
    session.apply(Command::OpenScene { contents })?;
    Ok(summary)
}

/// 保存场景文件：先过保存命令的权限与内存校验，再构建 v1 文档并原子替换。
pub fn save_scene_file(
    session: &mut EditorSession,
    path: Option<&Path>,
    token: Option<&str>,
) -> Result<SaveReport> {
    session.apply(Command::SaveScene {
        path: path.map(PathBuf::from),
    })?;
    let target = path
        .map(PathBuf::from)
        .or_else(|| session.document_path().map(PathBuf::from))
        .ok_or_else(|| anyhow!("当前会话没有场景文档路径，无法保存场景"))?;
    let (document, relative_paths) = build_document(session, &target)?;
    let environment = document.environment.clone();
    let outcome = match token {
        Some(token) => storage::save_document_with_token(&target, &document, token)?,
        None => storage::save_document(&target, &document)?,
    };
    let document_path = outcome.target.clone();
    session.mark_saved(&document_path, &relative_paths);
    session.mark_saved_environment(environment);
    Ok(SaveReport {
        outcome,
        document_path,
        relative_paths,
    })
}

fn build_document(
    session: &EditorSession,
    target: &Path,
) -> Result<(SceneDocument, Vec<(AssetId, PathBuf)>)> {
    let root = storage::document_root(target)?;
    let mut assets = Vec::new();
    let mut relative_paths = Vec::new();
    for id in session.scene().asset_order() {
        let entry = session
            .asset(id)
            .ok_or_else(|| anyhow!("资产表缺少场景登记的资产 {}，无法保存", id.as_str()))?;
        let path = entry
            .path
            .as_ref()
            .ok_or_else(|| anyhow!("资产 {} 缺少来源路径，无法保存场景", id.as_str()))?;
        let relative = if entry.missing.is_some() {
            storage::relative_to_root_allow_missing(&root, path)
        } else {
            storage::relative_to_root(&root, path)
        }
        .with_context(|| {
            format!(
                "资产 {} 的路径 {} 无法写入场景目录授权根内的相对路径",
                id.as_str(),
                path.display()
            )
        })?;
        let normalized = storage::normalize_relative_path(&slash_path(&relative))?;
        let text = slash_path(&normalized);
        relative_paths.push((id.clone(), normalized));
        assets.push(AssetDocument {
            id: id.as_str().to_string(),
            path: text,
        });
    }
    let mut objects = Vec::with_capacity(session.scene().instance_count());
    for id in session.scene().instance_order() {
        let instance = session
            .scene()
            .instance(id)
            .ok_or_else(|| anyhow!("实例顺序引用了不存在的实例 {}", id.as_str()))?;
        objects.push(object_document(instance));
    }
    let environment = environment_for_target(session, target)?;
    let author = session.author();
    let document = SceneDocument {
        version: storage::SCENE_VERSION,
        assets,
        objects,
        lights: author.lights.clone(),
        environment,
        cameras: author.cameras.clone(),
        default_camera: author.default_camera.clone(),
    };
    storage::validate_document(&document)?;
    Ok((document, relative_paths))
}

/// 保存时写出的环境对象：另存为时把可解释环境的 HDRI 相对路径按新文档目录重算；
/// 原地保存、未解释环境与无 HDRI 环境原样写回，其他字段逐项保留。
fn environment_for_target(session: &EditorSession, target: &Path) -> Result<Value> {
    let raw = session.author().environment.clone();
    let Ok(environment) = interpret_environment(&raw) else {
        return Ok(raw);
    };
    let Some(hdri) = environment.hdri.as_deref() else {
        return Ok(raw);
    };
    if session
        .document_path()
        .is_some_and(|current| same_document_path(current, target))
    {
        return Ok(raw);
    }
    let rewritten = hdri_for_target(session.document_path(), target, hdri)?;
    if rewritten == hdri {
        return Ok(raw);
    }
    let mut object = match raw {
        Value::Object(object) => object,
        other => return Ok(other),
    };
    object.insert("hdri".to_string(), Value::String(rewritten));
    Ok(Value::Object(object))
}

/// 按新文档目录重算 HDRI 相对路径；无法落入新授权根时返回可读中文错误。
fn hdri_for_target(old_document: Option<&Path>, target: &Path, hdri: &str) -> Result<String> {
    let new_root = storage::document_root(target)?;
    let old_relative = storage::normalize_relative_path(hdri).with_context(|| {
        format!(
            "环境 HDRI 路径「{hdri}」不是有效的文档相对路径，无法另存为 {}",
            target.display()
        )
    })?;
    let old_absolute = match old_document {
        Some(old) => {
            storage::resolve_asset_path(&storage::document_root(old)?, hdri)
                .with_context(|| format!("环境 HDRI 路径「{hdri}」在当前文档目录下越界或无效"))?
                .absolute
        }
        None => new_root.join(old_relative),
    };
    let relative =
        storage::relative_to_root_allow_missing(&new_root, &old_absolute).with_context(|| {
            format!(
                "环境 HDRI 路径「{hdri}」无法得到新文档目录授权根内的相对路径，拒绝保存到 {}",
                target.display()
            )
        })?;
    let normalized = storage::normalize_relative_path(&slash_path(&relative))?;
    Ok(slash_path(&normalized))
}

fn same_document_path(current: &Path, target: &Path) -> bool {
    match (
        storage::resolve_path(current),
        storage::resolve_path(target),
    ) {
        (Ok(current), Ok(target)) => current == target,
        _ => current == target,
    }
}

fn object_document(instance: &crate::scene::Instance) -> ObjectDocument {
    let transform = instance.transform;
    ObjectDocument {
        id: instance.id.as_str().to_string(),
        name: instance.name.clone(),
        asset: instance
            .asset
            .as_ref()
            .map(|asset| asset.as_str().to_string()),
        parent: instance
            .parent
            .as_ref()
            .map(|parent| parent.as_str().to_string()),
        translation: [
            transform.translation.x,
            transform.translation.y,
            transform.translation.z,
        ],
        rotation: [
            transform.rotation.x,
            transform.rotation.y,
            transform.rotation.z,
            transform.rotation.w,
        ],
        scale: [transform.scale.x, transform.scale.y, transform.scale.z],
        visible: instance.visible,
        locked: instance.locked,
    }
}

/// 重新关联资产：路径按场景目录授权根校验，加载成功后经命令更新并保留实例位置。
pub fn relink_scene_asset(
    session: &mut EditorSession,
    id: &str,
    input: &Path,
    loader: AssetLoader<'_>,
) -> Result<String> {
    let asset_id = AssetId::new(id)?;
    ensure!(
        session.asset(&asset_id).is_some(),
        "资产 {id} 不存在，无法重新关联"
    );
    let document_path = session
        .document_path()
        .ok_or_else(|| anyhow!("当前会话没有场景文档路径，无法重新关联资产"))?;
    let root = storage::document_root(document_path)?;
    let (relative, absolute) = storage::resolve_relink_path(&root, input)?;
    storage::validate_external_inputs(&root, asset_id.as_str(), &absolute)?;
    let data = loader(&absolute)
        .with_context(|| format!("重新关联资产 {id} 加载 {} 失败", absolute.display()))?;
    storage::validate_external_list(
        &root,
        asset_id.as_str(),
        data.external_inputs.iter().map(PathBuf::as_path),
    )
    .with_context(|| format!("重新关联资产 {id} 的外部资源越界或非法"))?;
    let references = session
        .scene()
        .instances()
        .filter(|instance| instance.asset.as_ref() == Some(&asset_id))
        .count();
    session.apply(Command::RelinkAsset {
        id: asset_id,
        path: absolute,
        relative_path: relative.clone(),
        data,
    })?;
    Ok(format!(
        "已重新关联资产 {id} -> {}（{references} 个引用实例保留 ID 与位置）",
        slash_path(&relative)
    ))
}

/// 脚本宿主实现：无状态，真实读写由上述函数与调用方传入的加载器完成。
pub struct FileHost;

impl ScriptHost for FileHost {
    fn open_scene(
        &mut self,
        session: &mut EditorSession,
        path: &Path,
        loader: AssetLoader<'_>,
    ) -> Result<String> {
        open_scene_file(session, path, loader)
    }

    fn save_scene(&mut self, session: &mut EditorSession, path: Option<&Path>) -> Result<String> {
        let report = save_scene_file(session, path, None)?;
        Ok(format_save_report(&report))
    }

    fn relink_asset(
        &mut self,
        session: &mut EditorSession,
        id: &AssetId,
        path: &Path,
        loader: AssetLoader<'_>,
    ) -> Result<String> {
        relink_scene_asset(session, id.as_str(), path, loader)
    }
}

/// 供测试确认：从作者配置构造空的编辑器作者配置（字段一一对应）。
pub fn author_config_from_storage(author: storage::SceneAuthor) -> AuthorConfig {
    AuthorConfig {
        lights: author.lights,
        environment: author.environment,
        cameras: author.cameras,
        default_camera: author.default_camera,
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::Arc};

    use serde_json::{Value, json};

    use super::*;
    use crate::{
        asset::AssetData,
        editor::{Command, EditorSession, Mode},
        scene::EnvironmentDesc,
    };

    fn temp_root(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("stage-p4-persist-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("创建测试目录");
        root
    }

    fn write_scene(path: &Path, environment: Value) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = json!({
            "version": 1,
            "assets": [],
            "objects": [],
            "lights": [],
            "environment": environment,
            "cameras": [],
            "default_camera": null,
        })
        .to_string();
        fs::write(path, text).unwrap();
    }

    fn open(session: &mut EditorSession, path: &Path) {
        let mut loader =
            |_: &Path| -> Result<Arc<AssetData>> { anyhow::bail!("空场景不应加载资产") };
        open_scene_file(session, path, &mut loader).expect("打开场景");
    }

    fn read_json(path: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn save_as_recomputes_hdri_relative_to_new_document_root() {
        let base = temp_root("hdri-save-as");
        let old_scene = base.join("old").join("scene.json");
        write_scene(
            &old_scene,
            json!({"hdri": "env/studio.hdr", "exposure": 1.5, "tonemap": "aces"}),
        );
        let mut session = EditorSession::new(Mode::Edit);
        open(&mut session, &old_scene);

        let target = base.join("copy.json");
        let report = save_scene_file(&mut session, Some(&target), None).unwrap();
        assert!(report.document_path.ends_with("copy.json"));
        let saved = read_json(&target);
        assert_eq!(saved["environment"]["hdri"], json!("old/env/studio.hdr"));
        assert_eq!(
            saved["environment"]["exposure"],
            json!(1.5),
            "其余字段原样保留"
        );
        assert_eq!(saved["environment"]["tonemap"], json!("aces"));
        assert_eq!(
            session.author().environment["hdri"],
            json!("old/env/studio.hdr"),
            "会话环境与写盘文档同步"
        );
    }

    #[test]
    fn save_as_rejects_hdri_outside_new_root_without_rewriting() {
        let base = temp_root("hdri-reject");
        let old_scene = base.join("a").join("scene.json");
        let environment = json!({"hdri": "env/studio.hdr"});
        write_scene(&old_scene, environment.clone());
        let original_bytes = fs::read(&old_scene).unwrap();
        let target_dir = base.join("b");
        fs::create_dir_all(&target_dir).unwrap();
        let target = target_dir.join("scene.json");

        let mut session = EditorSession::new(Mode::Edit);
        open(&mut session, &old_scene);
        let document_before = session.document_path().map(Path::to_path_buf);
        let error = save_scene_file(&mut session, Some(&target), None).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains("授权根") || message.contains("无法写入相对路径"),
            "{message}"
        );
        assert!(!target.exists(), "拒绝保存不得创建目标");
        assert_eq!(
            fs::read(&old_scene).unwrap(),
            original_bytes,
            "不得改写原文档"
        );
        assert_eq!(
            session.document_path().map(Path::to_path_buf),
            document_before,
            "失败不得切换当前文档"
        );
        assert_eq!(session.author().environment, environment);
    }

    #[test]
    fn in_place_save_keeps_hdri_relative_path() {
        let base = temp_root("hdri-inplace");
        let scene_path = base.join("scene.json");
        let environment = json!({"hdri": "env/studio.hdr", "background": {"enabled": false}});
        write_scene(&scene_path, environment.clone());
        let mut session = EditorSession::new(Mode::Edit);
        open(&mut session, &scene_path);

        save_scene_file(&mut session, None, None).unwrap();
        assert_eq!(read_json(&scene_path)["environment"], environment);
        assert_eq!(session.author().environment, environment);

        save_scene_file(&mut session, Some(&scene_path), None).unwrap();
        assert_eq!(read_json(&scene_path)["environment"], environment);
    }

    #[test]
    fn save_as_leaves_uninterpreted_environment_untouched() {
        let base = temp_root("env-raw");
        let old_scene = base.join("a").join("scene.json");
        let environment = json!({"ambient": 0.25, "sky": "dusk"});
        write_scene(&old_scene, environment.clone());
        let target_dir = base.join("b");
        fs::create_dir_all(&target_dir).unwrap();
        let target = target_dir.join("scene.json");

        let mut session = EditorSession::new(Mode::Edit);
        open(&mut session, &old_scene);
        save_scene_file(&mut session, Some(&target), None).unwrap();
        assert_eq!(read_json(&target)["environment"], environment);
    }

    #[test]
    fn unsaved_session_rejects_escaping_hdri_on_save() {
        let base = temp_root("env-escape");
        let mut session = EditorSession::new(Mode::Edit);
        let mut environment = EnvironmentDesc::default();
        environment.hdri = Some("../escape.hdr".to_string());
        session
            .apply(Command::SetEnvironment { environment })
            .unwrap();
        let target = base.join("scene.json");
        let error = save_scene_file(&mut session, Some(&target), None).unwrap_err();
        assert!(format!("{error:#}").contains("授权根"), "{error:#}");
        assert!(!target.exists());
    }
}
