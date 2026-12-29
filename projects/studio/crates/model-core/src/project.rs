//! 工程数据工作目录。
//!
//! 编辑模型产生的数据（标注、骨架、权重、修形）集中存放在工作目录，由 GLB 的
//! 规范化绝对路径索引。重命名或删除模型即视为新模型，旧数据成为孤儿留在原处。
//!
//! 规则见 `蓝图/工程数据工作目录方案.md`（仓库根相对）。本模块只提供底座：
//! 工作目录解析、路径索引、互斥锁与原子写；各类数据的读写仍在各自模块。

mod content;
use anyhow::{Context, Result, bail, ensure};
pub use content::check_model;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

/// 工作目录覆盖环境变量。开发与测试用，沿用 `MODEL_BONES_STUDIO_ROOT` 的套路。
pub const WORKDIR_ENV: &str = "MODEL_BONES_STUDIO_WORKDIR";

const SETTINGS_FILE: &str = "settings.json";
const INDEX_FILE: &str = "index.json";
const INDEX_LOCK_FILE: &str = ".index.lock";
const MODELS_DIR: &str = "models";
const LOCK_FILE: &str = ".lock";
const INDEX_VERSION: u32 = 1;
/// 键名分配上限，防止异常索引导致无界循环。
const MAX_KEY_ATTEMPTS: u32 = 10_000;
const MAX_KEY_STEM_CHARS: usize = 48;

/// 进程内串行化索引读写；跨进程由 `INDEX_LOCK_FILE` 负责。
static INDEX_GUARD: Mutex<()> = Mutex::new(());

/// 进程内工作目录覆盖，见 [`set_workdir_override`]。
static WORKDIR_OVERRIDE: RwLock<Option<PathBuf>> = RwLock::new(None);

/// 当前打开的工程，持有会话锁。切换模型时整体替换。
static CURRENT: RwLock<Option<Arc<ProjectPaths>>> = RwLock::new(None);

/// 本进程已打开的工程，按规范化路径索引；避免同进程重复争用文件锁。
static OPEN: Mutex<BTreeMap<PathBuf, Arc<ProjectPaths>>> = Mutex::new(BTreeMap::new());

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workdir: Option<PathBuf>,
    /// 视口光照预设，属于应用级偏好。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shading_mode: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct Index {
    version: u32,
    models: BTreeMap<String, Entry>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            version: INDEX_VERSION,
            models: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct Entry {
    key: String,
    last_opened_unix: u64,
}

/// 工程数据的分组目录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Annotations,
    Rig,
    Skin,
    Morphs,
    Cache,
    Backups,
    Exports,
}

impl Group {
    fn as_str(self) -> &'static str {
        match self {
            Group::Annotations => "annotations",
            Group::Rig => "rig",
            Group::Skin => "skin",
            Group::Morphs => "morphs",
            Group::Cache => "cache",
            Group::Backups => "backups",
            Group::Exports => "exports",
        }
    }
}

/// 一个模型的工程数据位置。持有期间独占该工程目录，Drop 时释放。
pub struct ProjectPaths {
    workdir: PathBuf,
    model: PathBuf,
    key: String,
    dir: PathBuf,
    _lock: LockFile,
}

impl ProjectPaths {
    /// 按当前工作目录设置打开模型工程。
    pub fn open(model: &Path) -> Result<Self> {
        Self::open_in(&workdir()?, model)
    }

    /// 在指定工作目录下打开模型工程。测试用此入口，避免改写全局环境变量。
    pub fn open_in(workdir: &Path, model: &Path) -> Result<Self> {
        let model = model
            .canonicalize()
            .with_context(|| format!("无法定位模型 {}", model.display()))?;
        ensure!(model.is_file(), "模型路径必须是文件：{}", model.display());

        let models_dir = workdir.join(MODELS_DIR);
        fs::create_dir_all(&models_dir).with_context(|| {
            format!(
                "工作目录不可用，请检查目录权限和剩余空间。\n{}",
                models_dir.display()
            )
        })?;

        let key = {
            let _guard = INDEX_GUARD
                .lock()
                .map_err(|_| anyhow::anyhow!("索引锁已失效"))?;
            let _file_lock = LockFile::acquire(workdir, INDEX_LOCK_FILE)?;
            let mut index = load_index(workdir)?;
            let id = model.to_string_lossy().into_owned();
            let key = match index.models.get(&id) {
                Some(entry) => entry.key.clone(),
                None => allocate_key(&index, &models_dir, &model)?,
            };
            index.models.insert(
                id,
                Entry {
                    key: key.clone(),
                    last_opened_unix: now_unix(),
                },
            );
            let bytes = serde_json::to_vec_pretty(&index).context("序列化索引失败")?;
            write_atomic(&workdir.join(INDEX_FILE), &bytes)?;
            key
        };

        let dir = models_dir.join(&key);
        fs::create_dir_all(&dir).with_context(|| format!("无法创建工程目录 {}", dir.display()))?;
        let lock = LockFile::acquire(&dir, LOCK_FILE)
            .map_err(|error| anyhow::anyhow!("{error}（工程目录 {}）", dir.display()))?;
        let project = Self {
            workdir: workdir.to_path_buf(),
            model,
            key,
            dir,
            _lock: lock,
        };
        project.verify()?;
        Ok(project)
    }

    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// 规范化后的模型路径，同时是索引键。
    pub fn model(&self) -> &Path {
        &self.model
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// 该模型的工程目录。
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn project_file(&self) -> PathBuf {
        self.dir.join("project.json")
    }

    pub fn group(&self, group: Group) -> PathBuf {
        self.dir.join(group.as_str())
    }

    /// 某个分组下的数据文件路径。父目录由写入方按需创建。
    pub fn file(&self, group: Group, name: &str) -> PathBuf {
        self.group(group).join(name)
    }

    /// 确保分组目录存在，返回该目录。
    pub fn ensure_group(&self, group: Group) -> Result<PathBuf> {
        let dir = self.group(group);
        fs::create_dir_all(&dir).with_context(|| format!("无法创建目录 {}", dir.display()))?;
        Ok(dir)
    }
}

/// 工程数据文件名。下游只引用这里的常量，不再从 GLB 路径派生。
pub mod files {
    pub const BODY_LANDMARKS: &str = "body-landmarks.json";
    pub const BODY_REGIONS: &str = "body-regions.json";
    pub const PART_CLASSIFICATION: &str = "part-classification.json";
    pub const FINGER_DRAFT: &str = "finger-draft.json";
    pub const HAND_JOINTS: &str = "hand-joints.json";
    pub const FACEIT_LANDMARKS: &str = "faceit-landmarks.json";
    pub const FACEIT_RIG: &str = "faceit-rig.json";
    pub const FACEIT_POSE_REANCHORED: &str = "faceit-pose-reanchored.json";
    pub const FACEIT_WEIGHTS: &str = "faceit-weights.json";
    pub const PAINTED_WEIGHTS: &str = "painted-weights.json";
    pub const FACEIT_MORPHS: &str = "faceit-morphs.json";
    /// 口腔部件（上下牙、舌头）几何，供 FaceIt 参考求值与运行时联动共用。
    pub const MOUTH_PARTS: &str = "mouth-parts.json";
    pub const SCULPT: &str = "sculpt.json";
}

/// 取得模型对应的工程。同一进程内按路径缓存，避免重复争锁；
/// 切换模型只更新「当前工程」，已打开的工程保持可用。
///
/// 下游按模型路径取侧车时走这里，签名保持不变，只是不再从 GLB 旁边派生。
pub fn paths_for(model: &Path) -> Result<Arc<ProjectPaths>> {
    resolve(model, false)
}

fn resolve(model: &Path, recheck: bool) -> Result<Arc<ProjectPaths>> {
    let model = model
        .canonicalize()
        .with_context(|| format!("无法定位模型 {}", model.display()))?;
    let mut open = OPEN
        .lock()
        .map_err(|_| anyhow::anyhow!("工程缓存锁已失效"))?;
    let project = match open.get(&model) {
        Some(project) => {
            if recheck {
                project.verify()?;
            }
            Arc::clone(project)
        }
        None => {
            let project = Arc::new(ProjectPaths::open(&model)?);
            open.insert(model.clone(), Arc::clone(&project));
            project
        }
    };
    drop(open);
    let mut current = CURRENT
        .write()
        .map_err(|_| anyhow::anyhow!("当前工程锁已失效"))?;
    *current = Some(Arc::clone(&project));
    Ok(project)
}

/// 按模型路径取某个工程数据文件。
pub fn data_path(model: &Path, group: Group, name: &str) -> Result<PathBuf> {
    Ok(paths_for(model)?.ensure_group(group)?.join(name))
}

/// 按模型路径取某个分组目录，必要时创建。
pub fn data_dir(model: &Path, group: Group) -> Result<PathBuf> {
    paths_for(model)?.ensure_group(group)
}

/// 当前打开的工程。
pub fn current() -> Result<Arc<ProjectPaths>> {
    CURRENT
        .read()
        .ok()
        .and_then(|guard| guard.clone())
        .context("尚未打开任何模型工程")
}

/// 当前工程下某个分组的数据文件路径。
pub fn data_file(group: Group, name: &str) -> Result<PathBuf> {
    Ok(current()?.file(group, name))
}

/// 释放本进程已打开的全部工程（测试与工具用）。
pub fn close_all() {
    if let Ok(mut open) = OPEN.lock() {
        open.clear();
    }
    if let Ok(mut current) = CURRENT.write() {
        *current = None;
    }
}

/// 工作目录解析：环境变量 > 显式覆盖（测试与工具） > 设置文件 > `<exe目录>/workspace`。
pub fn workdir() -> Result<PathBuf> {
    let path = configured_workdir()?;
    crate::runtime::validate_output_path(&path)?;
    Ok(path)
}

fn configured_workdir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os(WORKDIR_ENV) {
        return Ok(PathBuf::from(dir));
    }
    if let Some(dir) = WORKDIR_OVERRIDE.read().ok().and_then(|guard| guard.clone()) {
        return Ok(dir);
    }
    if cfg!(debug_assertions) {
        let root = PathBuf::from("D:/code/model-bones-studio/workspace");
        if cfg!(test)
            || exe_dir()?
                .components()
                .any(|c| c.as_os_str() == "deps" || c.as_os_str() == "build")
        {
            return Ok(root
                .join("tests")
                .join(format!("{}-{}", std::process::id(), test_run())));
        }
        return Ok(root);
    }
    if let Some(settings) = read_settings()?
        && let Some(dir) = settings.workdir
    {
        return Ok(dir);
    }
    Ok(exe_dir()?.join("workspace"))
}

/// 进程内的工作目录覆盖，测试用，避免改写全局环境变量。
pub fn set_workdir_override(dir: Option<PathBuf>) {
    if let Ok(mut guard) = WORKDIR_OVERRIDE.write() {
        *guard = dir;
    }
}

fn exe_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("无法定位可执行文件")?;
    exe.parent()
        .map(Path::to_path_buf)
        .context("可执行文件缺少父目录")
}

/// 设置文件只放在 exe 同级：工作目录不可用时直接报错，不往用户目录兜底，
/// 免得数据散落到难以清理的位置。
pub fn settings_path() -> Result<PathBuf> {
    Ok(exe_dir()?.join(SETTINGS_FILE))
}

/// 记录自定义工作目录。写入 exe 同级的设置文件。
pub fn set_workdir(dir: &Path) -> Result<PathBuf> {
    update_settings(|settings| settings.workdir = Some(dir.to_path_buf()))
}

/// 视口光照预设，读不到时返回 `None`。
pub fn shading_mode() -> Option<u32> {
    read_settings().ok().flatten().and_then(|s| s.shading_mode)
}

/// 记录视口光照预设。
pub fn set_shading_mode(mode: u32) -> Result<PathBuf> {
    update_settings(|settings| settings.shading_mode = Some(mode))
}

fn update_settings(edit: impl FnOnce(&mut Settings)) -> Result<PathBuf> {
    let path = settings_path()?;
    let mut settings = read_settings()?.unwrap_or_default();
    edit(&mut settings);
    let bytes = serde_json::to_vec_pretty(&settings).context("序列化设置失败")?;
    write_atomic(&path, &bytes)?;
    Ok(path)
}

fn read_settings() -> Result<Option<Settings>> {
    let path = settings_path()?;
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&path).with_context(|| format!("读取 {} 失败", path.display()))?;
    let settings: Settings =
        serde_json::from_slice(&bytes).with_context(|| format!("解析 {} 失败", path.display()))?;
    Ok(Some(settings))
}

fn load_index(workdir: &Path) -> Result<Index> {
    let path = workdir.join(INDEX_FILE);
    if !path.is_file() {
        return Ok(Index::default());
    }
    let bytes = fs::read(&path).with_context(|| format!("读取 {} 失败", path.display()))?;
    let index: Index =
        serde_json::from_slice(&bytes).with_context(|| format!("解析 {} 失败", path.display()))?;
    ensure!(
        index.version == INDEX_VERSION,
        "工作目录索引版本 {} 不受支持（当前支持 {INDEX_VERSION}）",
        index.version
    );
    Ok(index)
}

/// 键名只用于目录名，非法字符替换为下划线；冲突时追加序号。
fn sanitize(stem: &str) -> String {
    let mut out: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out.push_str("model");
    }
    if let Some((end, _)) = out.char_indices().nth(MAX_KEY_STEM_CHARS) {
        out.truncate(end);
    }
    out
}

fn allocate_key(index: &Index, models_dir: &Path, model: &Path) -> Result<String> {
    let stem = model
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let base = sanitize(&stem);
    let used: BTreeSet<&str> = index
        .models
        .values()
        .map(|entry| entry.key.as_str())
        .collect();
    for n in 0..MAX_KEY_ATTEMPTS {
        let key = if n == 0 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        // 索引里没有、磁盘上也没有，才能安全新建；否则会撞上孤儿目录。
        if !used.contains(key.as_str()) && !models_dir.join(&key).exists() {
            return Ok(key);
        }
    }
    bail!("无法为 {} 分配工程目录名", model.display())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// 原子写：临时文件 → `sync_all` → `rename`。失败时不留半成品。
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} 缺少父目录", path.display()))?;
    fs::create_dir_all(parent).with_context(|| format!("无法创建目录 {}", parent.display()))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = parent.join(format!(
        "{name}.{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file =
        fs::File::create_new(&tmp).with_context(|| format!("无法创建 {}", tmp.display()))?;
    let result = (|| -> Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.with_context(|| format!("写入 {} 失败", path.display()))
}

fn test_run() -> u128 {
    static RUN: std::sync::OnceLock<u128> = std::sync::OnceLock::new();
    *RUN.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    })
}

// 锁由系统随句柄释放，进程异常退出也不用手动清理锁文件。
struct LockFile {
    _handle: fs::File,
}
impl LockFile {
    fn acquire(dir: &Path, name: &str) -> Result<Self> {
        let path = dir.join(name);
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("无法打开锁文件 {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _handle: file }),
            Err(std::fs::TryLockError::WouldBlock) => {
                bail!("正被另一个实例占用：{}", path.display())
            }
            Err(error) => bail!("无法锁定 {}：{error}", path.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_root(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = workdir()
            .unwrap()
            .join(format!("mb-project-{tag}-{}-{n}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"glb").unwrap();
    }

    #[test]
    fn same_path_reuses_key_and_new_path_gets_new_key() {
        let root = temp_root("reuse");
        let a = root.join("a.glb");
        let b = root.join("b.glb");
        touch(&a);
        touch(&b);

        let first = ProjectPaths::open_in(&root.join("ws"), &a).unwrap();
        let key_a = first.key().to_string();
        drop(first);

        let again = ProjectPaths::open_in(&root.join("ws"), &a).unwrap();
        assert_eq!(again.key(), key_a, "同一路径必须复用工程目录");

        let other = ProjectPaths::open_in(&root.join("ws"), &b).unwrap();
        assert_ne!(other.key(), key_a, "不同路径必须独立");
        assert_eq!(other.key(), "b");
    }

    #[test]
    fn moved_model_is_a_new_project_and_old_data_stays() {
        let root = temp_root("moved");
        let a = root.join("a.glb");
        touch(&a);
        let workdir = root.join("ws");
        let old = ProjectPaths::open_in(&workdir, &a).unwrap();
        let old_dir = old.dir().to_path_buf();
        let annotation = old.file(Group::Annotations, "body-landmarks.json");
        write_atomic(&annotation, b"{}").unwrap();
        drop(old);

        let b = root.join("b.glb");
        fs::rename(&a, &b).unwrap();
        let new = ProjectPaths::open_in(&workdir, &b).unwrap();
        assert_ne!(new.dir(), old_dir, "重命名后视为新模型");
        assert!(old_dir.is_dir(), "孤儿数据必须保留");
        assert!(old_dir.join("annotations/body-landmarks.json").is_file());
    }

    #[test]
    fn second_instance_cannot_lock_same_project() {
        let root = temp_root("lock");
        let model = root.join("a.glb");
        touch(&model);
        let workdir = root.join("ws");
        let _held = ProjectPaths::open_in(&workdir, &model).unwrap();
        let error = match ProjectPaths::open_in(&workdir, &model) {
            Err(error) => error,
            Ok(_) => panic!("第二个实例必须被拒绝"),
        };
        assert!(
            error.to_string().contains("另一个实例"),
            "冲突必须明确报错：{error}"
        );
    }

    #[test]
    fn paths_for_reuses_the_open_project_and_switches_on_new_model() {
        let root = temp_root("paths-for");
        let workdir = workdir().unwrap();
        let a = root.join("a.glb");
        let b = root.join("b.glb");
        touch(&a);
        touch(&b);
        // 并行测试不修改进程级工作目录。

        let first = paths_for(&a).unwrap();
        assert_eq!(first.workdir(), workdir, "必须使用覆盖的工作目录");
        let again = paths_for(&a).unwrap();
        assert!(Arc::ptr_eq(&first, &again), "同一模型必须复用已打开的工程");

        let second = paths_for(&b).unwrap();
        assert_ne!(second.key(), first.key(), "切换模型必须换工程目录");

        assert!(Arc::ptr_eq(&first, &paths_for(&a).unwrap()));
    }

    #[test]
    fn write_atomic_replaces_content_without_leaving_temp() {
        let root = temp_root("atomic");
        let path = root.join("nested/dir/file.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        let leftovers: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "不得残留临时文件");
    }

    #[test]
    fn key_avoids_illegal_characters_and_collisions() {
        let root = temp_root("key");
        let workdir = root.join("ws");
        let odd = root.join("a b+c!.glb");
        touch(&odd);
        let first = ProjectPaths::open_in(&workdir, &odd).unwrap();
        let key = first.key().to_string();
        drop(first);
        assert_eq!(key, "a_b_c_");
        assert!(!key.contains(':') && !key.contains('?'));

        // 同名不同目录：键名冲突时必须追加序号。
        let other_dir = root.join("sub");
        let twin = other_dir.join("a b+c!.glb");
        touch(&twin);
        let second = ProjectPaths::open_in(&workdir, &twin).unwrap();
        assert_ne!(second.key(), key, "同名模型必须分到不同工程目录");
    }
}
