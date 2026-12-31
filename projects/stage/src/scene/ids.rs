//! 稳定 ID：资产 ID 与实例 ID。持久化用字符串，不用数组下标、名称或显存地址。

use anyhow::{Result, ensure};

/// 资产 ID：稳定字符串，持久化用，不用数组下标、名称或显存地址。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetId(String);

/// 实例 ID：与资产 ID 分离，同样是稳定字符串。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceId(String);

/// 校验稳定 ID：非空、无空白。
fn checked_id(kind: &str, value: impl Into<String>) -> Result<String> {
    let value = value.into();
    ensure!(!value.trim().is_empty(), "{kind} 不能为空");
    ensure!(
        !value.chars().any(char::is_whitespace),
        "{kind} 不能含空白字符：{value}"
    );
    Ok(value)
}

impl AssetId {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        Ok(Self(checked_id("资产 ID", value)?))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl InstanceId {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        Ok(Self(checked_id("实例 ID", value)?))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
