//! 大模型接入。`Llm` trait 保持可替换；本模块提供配置与具体适配器。
//! 配置全部外置到 configs/llm.json，密钥不写进源码与版本库。
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub mod siliconflow;
pub use siliconflow::SiliconFlowLlm;

pub const DEFAULT_MODEL: &str = "deepseek-ai/DeepSeek-V3";
pub const DEFAULT_BASE_URL: &str = "https://api.siliconflow.cn/v1";
pub const DEFAULT_KEY_ENV: &str = "SILICONFLOW_API_KEY";
/// 语音对话风格指令：后续接 TTS，回复必须是可直接朗读的短句。
pub const DEFAULT_STYLE: &str = "你是一个正在与用户实时语音对话的数字人。请始终用口语化的中文直接回答，每次回复控制在两句话以内，不要使用 Markdown、编号列表或表情符号。";

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    /// `mock` 使用内置模拟回复；`siliconflow` 使用 SiliconFlow 的 OpenAI 兼容接口。
    pub provider: String,
    pub model: String,
    pub base_url: String,
    /// 优先读取的环境变量名。
    pub api_key_env: String,
    /// 直接写入配置的密钥（不推荐，优先用环境变量或 api_key_file）。
    pub api_key: String,
    /// 存放密钥的单行文本文件；相对路径以配置文件所在目录为基准。
    pub api_key_file: Option<PathBuf>,
    pub max_tokens: u32,
    pub temperature: f32,
    /// 单次请求等待首字节与相邻数据块的最长秒数；流式输出不受总时长限制。
    pub timeout_s: u64,
    /// 追加在人格提示词之前的输出风格指令。
    pub style: String,
}
impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: "mock".into(),
            model: DEFAULT_MODEL.into(),
            base_url: DEFAULT_BASE_URL.into(),
            api_key_env: DEFAULT_KEY_ENV.into(),
            api_key: String::new(),
            api_key_file: None,
            max_tokens: 512,
            temperature: 0.7,
            timeout_s: 60,
            style: DEFAULT_STYLE.into(),
        }
    }
}
impl LlmConfig {
    /// 读取配置；未指定 api_key_file 时默认取配置文件旁的 llm.key。
    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path)
            .with_context(|| format!("读取大模型配置失败: {}", path.display()))?;
        let mut cfg: Self =
            serde_json::from_str(&s).with_context(|| format!("解析大模型配置失败: {}", path.display()))?;
        if cfg.api_key_file.is_none() {
            cfg.api_key_file = Some(path.with_file_name("llm.key"));
        }
        cfg.validate()?;
        Ok(cfg)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            matches!(self.provider.as_str(), "mock" | "siliconflow"),
            "llm.provider 只支持 mock 或 siliconflow"
        );
        ensure!(!self.model.trim().is_empty(), "llm.model 不能为空");
        // api_key_env 是环境变量的名字；误把密钥填进这里时直接指出，避免拿着密钥当变量名去查找。
        ensure!(
            !self.api_key_env.is_empty()
                && self.api_key_env.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
            "llm.api_key_env 应填环境变量名（如 SILICONFLOW_API_KEY）；密钥本身请写入环境变量或 api_key_file 指定的文件"
        );
        ensure!(self.base_url.starts_with("https://"), "llm.base_url 必须是 https 地址");
        ensure!(self.max_tokens > 0, "llm.max_tokens 必须为正");
        ensure!((0.0..=2.0).contains(&self.temperature), "llm.temperature 必须在 0..2");
        ensure!(self.timeout_s > 0, "llm.timeout_s 必须为正");
        Ok(())
    }
    pub fn is_real(&self) -> bool {
        self.provider == "siliconflow"
    }
    /// 依次尝试：环境变量 → 配置内密钥 → 密钥文件。返回去空白后的密钥。
    pub fn resolve_key(&self) -> Option<String> {
        if let Ok(k) = std::env::var(&self.api_key_env) {
            if !k.trim().is_empty() {
                return Some(k.trim().to_owned());
            }
        }
        if !self.api_key.trim().is_empty() {
            return Some(self.api_key.trim().to_owned());
        }
        let path = self.api_key_file.as_ref()?;
        let text = std::fs::read_to_string(path).ok()?;
        let key = text.trim();
        (!key.is_empty()).then(|| key.to_owned())
    }
    /// 界面显示用的短名称，如 `DeepSeek-V3`。
    pub fn short_model(&self) -> &str {
        self.model.rsplit('/').next().unwrap_or(&self.model)
    }
}
