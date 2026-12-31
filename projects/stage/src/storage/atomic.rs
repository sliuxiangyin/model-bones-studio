//! 场景文件安全保存：同目录独占临时文件、回读校验、替换后摘要。
//!
//! 写入失败、临时文件校验失败或替换失败时只清理本次创建的临时文件，
//! 旧文件保持原样；不支持版本或非法文档在写盘前就被校验拒绝。
//!
//! 临时文件回读要求解析结果与内存文档严格相等，不做任何容差：结构、键集合、
//! 数组顺序、整数与浮点写法都必须一致。浮点逐位回读由 serde_json 的
//! `float_roundtrip` 特性保证（见 Cargo.toml）。

use std::{
    fs::{self, OpenOptions},
    io::Write as _,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::{
    document::{SceneDocument, document_to_json, parse_document_text},
    paths::{document_root, resolve_path},
    sha256::sha256_hex,
};

/// 覆盖已有目标前先校验它在磁盘上仍是受支持的 v1 场景文档；
/// 打开后被外部换成未知版本、损坏 JSON 或非法引用时拒绝覆盖并保留原文件。

/// 保存结果：目标、字节数与保存前后摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveOutcome {
    pub target: PathBuf,
    pub bytes: usize,
    pub sha256_before: Option<String>,
    pub sha256_after: String,
    pub temp_checked: bool,
}

/// 保存场景文档：自动生成临时文件标记。
pub fn save_document(target: &Path, document: &SceneDocument) -> Result<SaveOutcome> {
    let token = next_token();
    save_document_with_token(target, document, &token)
}

/// 指定临时文件标记保存，供确定性失败注入与测试使用。
pub fn save_document_with_token(
    target: &Path,
    document: &SceneDocument,
    token: &str,
) -> Result<SaveOutcome> {
    let json = document_to_json(document)?;
    let target = prepare_target(target, token)?;
    let existing = read_validated_target(&target)?;
    let sha256_before = existing.clone();
    let temporary = temporary_path(&target, token)?;
    write_temporary(&temporary, json.as_bytes())?;
    if let Err(error) = verify_temporary(&temporary, json.as_bytes(), document) {
        let _ = fs::remove_file(&temporary);
        return Err(error.context(format!(
            "临时文件 {} 校验失败，旧文件保持不变",
            temporary.display()
        )));
    }
    if let Err(error) = confirm_target_unchanged(&target, existing.as_deref()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    replace_file(&temporary, &target)?;
    let after_bytes = fs::read(&target)
        .with_context(|| format!("替换后回读场景文件 {} 失败", target.display()))?;
    ensure!(
        after_bytes == json.as_bytes(),
        "替换后场景文件内容与校验数据不一致：{}",
        target.display()
    );
    let sha256_after = sha256_hex(&after_bytes);
    Ok(SaveOutcome {
        target,
        bytes: after_bytes.len(),
        sha256_before,
        sha256_after,
        temp_checked: true,
    })
}

/// 规范化目标路径并确认文件名、目录与临时标记合法。
fn prepare_target(target: &Path, token: &str) -> Result<PathBuf> {
    let Some(name) = target.file_name().and_then(|name| name.to_str()) else {
        bail!("保存路径缺少有效文件名：{}", target.display());
    };
    ensure!(!name.is_empty(), "保存路径缺少文件名：{}", target.display());
    ensure!(
        !token.is_empty()
            && !token.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
            && !token.contains(".."),
        "临时文件标记无效：{token:?}"
    );
    let resolved = resolve_path(target)?;
    document_root(&resolved)?;
    if resolved.is_dir() {
        bail!("保存目标已存在且是目录：{}", resolved.display());
    }
    Ok(resolved)
}

fn temporary_path(target: &Path, token: &str) -> Result<PathBuf> {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .context("保存路径缺少文件名")?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(parent.join(format!(".{name}.{token}.tmp")))
}

fn read_validated_target(target: &Path) -> Result<Option<String>> {
    let bytes = match fs::read(target) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("读取原场景文件 {} 失败", target.display()));
        }
    };
    let text = String::from_utf8(bytes.clone()).map_err(|error| {
        anyhow!(
            "保存目标 {} 已存在但不是 UTF-8 场景文本，拒绝覆盖：{error}",
            target.display()
        )
    })?;
    parse_document_text(&text).map_err(|error| {
        anyhow!(
            "保存目标 {} 已存在且无法作为受支持的 v1 场景文档校验，拒绝覆盖：{error:#}",
            target.display()
        )
    })?;
    Ok(Some(sha256_hex(&bytes)))
}

fn confirm_target_unchanged(target: &Path, expected: Option<&str>) -> Result<()> {
    let current = read_validated_target(target)?;
    ensure!(
        current.as_deref() == expected,
        "保存目标 {} 在写入期间被外部修改，拒绝覆盖（原文件保持不变）",
        target.display()
    );
    Ok(())
}

fn write_temporary(temporary: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temporary)
        .with_context(|| {
            format!(
                "独占创建临时文件 {} 失败，已存在的同名文件不会被覆盖",
                temporary.display()
            )
        })?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(temporary);
        return Err(error).with_context(|| format!("写入临时文件 {} 失败", temporary.display()));
    }
    Ok(())
}

fn verify_temporary(temporary: &Path, expected: &[u8], document: &SceneDocument) -> Result<()> {
    let bytes = fs::read(temporary)
        .with_context(|| format!("回读临时文件 {} 失败", temporary.display()))?;
    ensure!(bytes == expected, "临时文件内容与待写数据不一致");
    let text = String::from_utf8(bytes).map_err(|error| anyhow!("临时文件不是 UTF-8：{error}"))?;
    let parsed = parse_document_text(&text)?;
    // 严格相等：浮点逐位回读依赖 serde_json 的 float_roundtrip 特性。
    ensure!(parsed == *document, "临时文件解析结果与内存文档不一致");
    Ok(())
}

fn replace_file(temporary: &Path, target: &Path) -> Result<()> {
    if let Err(error) = fs::rename(temporary, target) {
        let _ = fs::remove_file(temporary);
        return Err(error).with_context(|| {
            format!(
                "替换场景文件 {} 失败，原文件保持不变（已清理临时文件）",
                target.display()
            )
        });
    }
    Ok(())
}

fn next_token() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or_default();
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{sequence}-{nanos}", std::process::id())
}
