//! 脚本文件步骤的输入输出预检：无头会话与界面脚本共用同一套口径。
//!
//! 脚本、资产（含 glTF 外部资源）、打开/重新关联的场景与恢复输入都算输入；
//! 报告、保存目标与界面取证产物算输出。唯一允许的输入输出重叠是
//! 「成功打开的当前文档」与它的原地保存：只豁免首次原地保存之前已经登记的
//! 该文档输入，后续同名输入、失败打开目标与其他输出仍按冲突拒绝，
//! 且拒绝发生在首次写入前。
//!
//! 保存可能成功，也可能在资产相对路径、写盘或目标校验时失败；失败时运行时
//! 保留原文档（或无文档分支）。预检按分支保守覆盖两种结果，后续无参保存与
//! 界面点击保存会登记所有可能当前文档的写入目标，不假定另存必定成功。

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::Result;

use crate::{
    asset::{AssetCache, declared_external_inputs},
    editor::ScriptStep,
    persist,
    preflight::{self, IoPath},
    storage,
};

struct InputEntry {
    io: IoPath,
    /// 该输入是场景文档本体（不是依赖或资产），可被原地保存单独豁免。
    scene_document: bool,
    exempt_save: bool,
}

#[derive(Clone)]
struct CurrentDocument {
    path: PathBuf,
    key: String,
}

pub struct ScriptIo {
    inputs: Vec<InputEntry>,
    outputs: Vec<IoPath>,
    save_output_keys: BTreeSet<String>,
    /// 每个保存目标路径是否所有可能分支上的保存都是当前文档的原地保存。
    save_all_in_place: BTreeMap<String, bool>,
    /// 预检中所有可能的当前文档分支；`None` 表示无文档分支。
    possible_documents: BTreeSet<Option<String>>,
    /// 每个可能文档 key 对应的规范路径，供无参保存与相对重新关联解析。
    document_paths: BTreeMap<String, PathBuf>,
}

impl Default for ScriptIo {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptIo {
    pub fn new() -> Self {
        let mut possible_documents = BTreeSet::new();
        possible_documents.insert(None);
        Self {
            inputs: Vec::new(),
            outputs: Vec::new(),
            save_output_keys: BTreeSet::new(),
            save_all_in_place: BTreeMap::new(),
            possible_documents,
            document_paths: BTreeMap::new(),
        }
    }

    pub fn add_input(&mut self, io: IoPath) -> usize {
        self.inputs.push(InputEntry {
            io,
            scene_document: false,
            exempt_save: false,
        });
        self.inputs.len() - 1
    }

    pub fn add_output(&mut self, io: IoPath) {
        self.outputs.push(io);
    }

    /// 资产输入：主文件与其声明的 glTF 外部缓冲/贴图都保护。
    pub fn add_asset_input(&mut self, label: impl Into<String>, path: &Path) -> usize {
        let index = self.add_input(IoPath::new(label, path));
        for external in declared_external_inputs(path) {
            self.add_input(IoPath::new(
                format!("外部资源 {}", external.display()),
                external,
            ));
        }
        index
    }

    /// 场景输入：场景文档本体与声明的资产/外部资源。返回本体输入下标。
    pub fn add_scene_input(&mut self, label: impl Into<String>, path: &Path) -> usize {
        self.add_scene_input_entry(label, path, true)
    }

    /// 登记场景输入；只有成功打开的本体才可在首次原地保存时豁免。
    fn add_scene_input_entry(
        &mut self,
        label: impl Into<String>,
        path: &Path,
        exemptible: bool,
    ) -> usize {
        let index = self.add_input(IoPath::new(label, path));
        self.inputs[index].scene_document = exemptible;
        for dependency in storage::declared_scene_dependencies(path) {
            self.add_input(IoPath::new(
                format!("场景资产或外部资源 {}", dependency.display()),
                dependency,
            ));
        }
        index
    }

    /// 标记确定的当前文档（调用方已确认它成功打开或载入）；成功打开会替换原分支。
    pub fn mark_current_document(&mut self, path: &Path) {
        let document = current_document(path);
        let key = document.key.clone();
        self.document_paths.insert(document.key, document.path);
        self.possible_documents.clear();
        self.possible_documents.insert(Some(key));
    }

    /// 记录一个可能成功切换到的当前文档分支。
    fn note_possible_document(&mut self, document: CurrentDocument) {
        self.document_paths
            .insert(document.key.clone(), document.path);
        self.possible_documents.insert(Some(document.key));
    }

    /// 界面点击保存：已有文档分支按各当前文档原地保存，无文档分支走首次保存路径。
    pub fn note_ui_click_save(&mut self, first_save_target: &Path) {
        let states = self.possible_documents.clone();
        let documents: Vec<CurrentDocument> = states
            .iter()
            .filter_map(|state| state.as_deref())
            .filter_map(|key| {
                self.document_paths.get(key).map(|path| CurrentDocument {
                    path: path.clone(),
                    key: key.to_string(),
                })
            })
            .collect();
        for document in documents {
            self.record_save(&document.key, &document.path, "保存目标", true);
        }
        if states.contains(&None) {
            let document = current_document(first_save_target);
            self.record_save(&document.key, first_save_target, "界面首次保存路径", false);
            if save_target_allows_update(&document.path) {
                self.note_possible_document(document);
            }
        }
    }

    /// 执行一条脚本步骤的 I/O 收集；不读写业务文件，只做只读探测。
    pub fn apply_step(&mut self, step: &ScriptStep) {
        match step {
            ScriptStep::ImportAsset { id, path } | ScriptStep::ExpectRejectImport { id, path } => {
                self.add_asset_input(format!("资产 {}", id.as_str()), path);
            }
            ScriptStep::OpenScene { path } => {
                let succeeded = scene_open_succeeds(path);
                let _index = self.add_scene_input_entry(
                    format!("场景文件 {}", path.display()),
                    path,
                    succeeded,
                );
                if succeeded {
                    self.mark_current_document(path);
                }
            }
            ScriptStep::ExpectRejectOpen { path } => {
                self.add_scene_input_entry(format!("场景文件 {}", path.display()), path, false);
            }
            ScriptStep::RelinkAsset { id, path } | ScriptStep::ExpectRejectRelink { id, path } => {
                for resolved in self.relink_input_paths(path) {
                    self.add_asset_input(format!("重新关联资产 {}", id.as_str()), &resolved);
                }
            }
            ScriptStep::SaveScene { path } | ScriptStep::ExpectRejectSave { path } => {
                self.apply_save(path.as_deref());
            }
            _ => {}
        }
    }

    /// 保存步骤：登记所有可能分支的写入目标，并把成功切换文档作为新的可能分支。
    fn apply_save(&mut self, explicit: Option<&Path>) {
        let states = self.possible_documents.clone();
        match explicit {
            Some(path) => {
                let document = current_document(path);
                let all_in_place = !states.is_empty()
                    && states
                        .iter()
                        .all(|state| state.as_deref() == Some(document.key.as_str()));
                self.record_save(&document.key, path, "保存目标", all_in_place);
                if save_target_allows_update(&document.path) {
                    self.note_possible_document(document);
                }
            }
            None => {
                let documents: Vec<CurrentDocument> = states
                    .iter()
                    .filter_map(|state| state.as_deref())
                    .filter_map(|key| {
                        self.document_paths.get(key).map(|path| CurrentDocument {
                            path: path.clone(),
                            key: key.to_string(),
                        })
                    })
                    .collect();
                for document in documents {
                    // 无参保存只在“当前文档就是它”的分支写入，各分支均为原地保存。
                    self.record_save(&document.key, &document.path, "保存目标", true);
                }
            }
        }
    }

    fn record_save(&mut self, key: &str, target: &Path, label: &str, in_place: bool) {
        let all_in_place = self
            .save_all_in_place
            .entry(key.to_string())
            .or_insert(true);
        *all_in_place &= in_place;
        let first_save = self.save_output_keys.insert(key.to_string());
        if first_save {
            self.outputs.push(IoPath::new(label, target.to_path_buf()));
        }
        if in_place && first_save {
            // 只豁免首次原地保存之前登记的当前文档本体；后续同名输入不再豁免，
            // 非原地保存或重复原地保存也不会追溯放行后加入的输入。
            for entry in &mut self.inputs {
                if entry.scene_document && normalized_key(&entry.io.path) == key {
                    entry.exempt_save = true;
                }
            }
        }
    }

    /// 全部步骤收集完成后统一校验输入输出冲突，失败时尚未写出任何文件。
    pub fn check(self) -> Result<()> {
        let ScriptIo {
            inputs,
            outputs,
            save_all_in_place,
            ..
        } = self;
        let inputs: Vec<IoPath> = inputs
            .into_iter()
            .filter(|entry| {
                if !entry.exempt_save {
                    return true;
                }
                let key = normalized_key(&entry.io.path);
                save_all_in_place.get(&key).copied() != Some(true)
            })
            .map(|entry| entry.io)
            .collect();
        preflight::check_io(&inputs, &outputs)
    }

    /// 相对重新关联路径按每个可能当前文档的父目录解析，全部登记为资产输入。
    fn relink_input_paths(&self, path: &Path) -> Vec<PathBuf> {
        if path.is_absolute() {
            return vec![path.to_path_buf()];
        }
        let mut out: Vec<PathBuf> = Vec::new();
        for state in &self.possible_documents {
            let resolved = match state {
                Some(key) => match self.document_paths.get(key) {
                    Some(document) => resolve_relink_input(Some(document.as_path()), path),
                    None => continue,
                },
                None => resolve_relink_input(None, path),
            };
            if !out
                .iter()
                .any(|existing| normalized_key(existing) == normalized_key(&resolved))
            {
                out.push(resolved);
            }
        }
        out
    }
}

fn current_document(path: &Path) -> CurrentDocument {
    let resolved = storage::resolve_path(path).unwrap_or_else(|_| path.to_path_buf());
    let key = normalized_key(&resolved);
    CurrentDocument {
        path: resolved,
        key,
    }
}

/// 探测打开是否成功：与运行时使用同一读取/校验/资产加载路径，不写任何文件。
fn scene_open_succeeds(path: &Path) -> bool {
    let mut cache = AssetCache::new();
    let mut loader = |asset_path: &Path| cache.load(asset_path);
    persist::load_scene_contents(path, &mut loader).is_ok()
}

fn save_target_allows_update(target: &Path) -> bool {
    // 与保存入口一致：父目录必须存在且为目录，缺失目录时 NotFound 不能当成可写。
    if storage::document_root(target).is_err() {
        return false;
    }
    match fs::read(target) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Ok(bytes) => std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| storage::parse_document_text(text).ok())
            .is_some(),
        Err(_) => false,
    }
}

fn resolve_relink_input(opened_doc: Option<&Path>, path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match opened_doc
        .and_then(Path::parent)
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        Some(base) => base.join(path),
        None => PathBuf::from(".").join(path),
    }
}

fn normalized_key(path: &Path) -> String {
    let resolved = storage::resolve_path(path).unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}
