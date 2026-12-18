//! SiliconFlow 文本生成（OpenAI 兼容）流式适配器。
//! 每次请求在独立线程里阻塞读取 SSE，并逐字推送给话轮引擎；
//! 话轮引擎丢弃数据流（让话/取消）时发送失败，线程随即结束，即取消生成。
use super::LlmConfig;
use crate::{Exchange, Llm, LlmRequest, ReplyStream};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

/// 单次响应体的读取上限，防止异常服务端无限输出。
const BODY_LIMIT: u64 = 8 * 1024 * 1024;
const CHANNEL: usize = 16;

pub struct SiliconFlowLlm {
    cfg: LlmConfig,
    key: String,
    agent: ureq::Agent,
    error: Arc<Mutex<Option<String>>>,
}
impl SiliconFlowLlm {
    pub fn new(cfg: LlmConfig) -> Result<Self> {
        cfg.validate()?;
        let hint = cfg.api_key_file.as_ref().map_or_else(
            || format!("环境变量 {}", cfg.api_key_env),
            |p| format!("环境变量 {} 或密钥文件 {}", cfg.api_key_env, p.display()),
        );
        let key = cfg
            .resolve_key()
            .ok_or_else(|| anyhow!("缺少 SiliconFlow API Key，请配置 {hint}"))?;
        let timeout = Some(Duration::from_secs(cfg.timeout_s));
        let config = ureq::Agent::config_builder()
            .timeout_connect(timeout)
            .timeout_send_request(timeout)
            .timeout_recv_body(timeout)
            // 错误状态码不自动转 Result：保留响应体，便于显示 401/429 的服务端说明。
            .http_status_as_error(false)
            .build();
        Ok(Self {
            cfg,
            key,
            agent: ureq::Agent::new_with_config(config),
            error: Arc::new(Mutex::new(None)),
        })
    }
    pub fn name(&self) -> String {
        format!("{} · SiliconFlow", self.cfg.short_model())
    }
    /// 把话轮请求转成 Chat Completions 的 messages：系统指令 → 最多 12 轮已播历史 → 本轮触发。
    pub fn messages(r: &LlmRequest, style: &str) -> Value {
        let mut messages = vec![json!({ "role": "system", "content": format!("{style}\n{}", r.system) })];
        for h in r.history.iter() {
            messages.push(json!({ "role": "user", "content": h.user }));
            // 历史只提交实际播出的内容，被打断而未播出的回复不进入上下文。
            if !h.heard.is_empty() {
                messages.push(json!({ "role": "assistant", "content": h.heard }));
            }
        }
        let trigger = if r.trigger.trim().is_empty() {
            "（用户暂时没有说话，请自然地延续刚才的话题）".to_owned()
        } else {
            r.trigger.clone()
        };
        messages.push(json!({ "role": "user", "content": trigger }));
        Value::Array(messages)
    }
}
impl Llm for SiliconFlowLlm {
    fn start(&mut self, r: &LlmRequest) -> ReplyStream {
        let (tx, rx) = mpsc::sync_channel(CHANNEL);
        let cfg = self.cfg.clone();
        let key = self.key.clone();
        let agent = self.agent.clone();
        let error = Arc::clone(&self.error);
        *error.lock().unwrap() = None;
        let body = json!({
            "model": cfg.model,
            "messages": Self::messages(r, &cfg.style),
            "stream": true,
            "max_tokens": cfg.max_tokens,
            "temperature": cfg.temperature,
        });
        std::thread::spawn(move || {
            let mut sent = 0usize;
            // 返回 false 表示接收端已丢弃：立即停止读取，取消本轮生成。
            // 闭包只借用 tx：保证错误先写入、通道后关闭，接收方不会在流结束时读到旧状态。
            let result = stream_reply(&agent, &cfg, &key, &body, |c| {
                sent += 1;
                tx.send(c).is_ok()
            });
            if let Err(e) = result {
                // 不把错误文本当作回复播出，避免污染对话历史；由界面单独提示。
                if sent == 0 {
                    *error.lock().unwrap() = Some(e.to_string());
                }
            }
            drop(tx);
        });
        ReplyStream::Async(rx)
    }
    fn last_error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }
    // 真实实现一律走 start()；同步接口仅用于模拟模型。
    fn stream(
        &mut self,
        _: &str,
        _: crate::Action,
        _: &[Exchange],
        _: &str,
    ) -> Box<dyn Iterator<Item = char>> {
        Box::new(std::iter::empty())
    }
}

/// 发起流式请求，把回复正文的每个字符交给 `on_char`。
fn stream_reply(
    agent: &ureq::Agent,
    cfg: &LlmConfig,
    key: &str,
    body: &Value,
    mut on_char: impl FnMut(char) -> bool,
) -> Result<()> {
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let request = agent
        .post(&url)
        .header("Authorization", &format!("Bearer {key}"))
        .header("Accept", "text/event-stream")
        .send_json(body);
    let mut response = request.context("连接 SiliconFlow 失败，请检查网络")?;
    // 401 密钥无效、403 无权限、429 限流、5xx 服务繁忙：带出服务端说明便于排查。
    if !response.status().is_success() {
        let status = response.status();
        let detail = response.body_mut().read_to_string().unwrap_or_default();
        let detail: String = detail.chars().take(240).collect();
        bail!("SiliconFlow 返回 {status}：{detail}");
    }
    let reader = response.body_mut().with_config().limit(BODY_LIMIT).reader();
    for line in BufReader::new(reader).lines() {
        let line = line.context("读取流式回复中断")?;
        let mut piece = String::new();
        if parse_sse_line(&line, &mut piece)? {
            break;
        }
        for c in piece.chars() {
            if !on_char(c) {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// 解析一行 SSE。返回 `true` 表示流结束。非数据行（注释、空行、事件名）直接忽略。
fn parse_sse_line(line: &str, out: &mut String) -> Result<bool> {
    let Some(data) = line.strip_prefix("data:") else {
        return Ok(false);
    };
    let data = data.trim();
    if data == "[DONE]" {
        return Ok(true);
    }
    let v: Value = serde_json::from_str(data).with_context(|| format!("无法解析流式数据: {data}"))?;
    // 推理模型的 reasoning_content 是思考过程，不朗读、不显示。
    if let Some(text) = v["choices"][0]["delta"]["content"].as_str() {
        out.push_str(text);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Exchange};

    #[test]
    fn parses_content_and_skips_reasoning() {
        let mut out = String::new();
        for line in [
            "",
            ": keep-alive",
            r#"data: {"choices":[{"delta":{"reasoning_content":"思考中"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"你好"}}]}"#,
            r#"data: {"choices":[{"delta":{"content":"，世界"},"finish_reason":"stop"}]}"#,
        ] {
            assert!(!parse_sse_line(line, &mut out).unwrap(), "{line}");
        }
        assert_eq!(out, "你好，世界");
        assert!(parse_sse_line("data: [DONE]", &mut out).unwrap());
    }

    #[test]
    fn rejects_malformed_data() {
        let mut out = String::new();
        assert!(parse_sse_line("data: not json", &mut out).is_err());
    }

    #[test]
    fn builds_messages_from_played_history_only() {
        let history = vec![
            Exchange { user: "第一问".into(), heard: "第一答".into() },
            Exchange { user: "被打断的问".into(), heard: String::new() },
        ];
        let r = LlmRequest {
            system: "[STRATEGY=RESPOND] 正常回应用户。".into(),
            action: Action::Respond,
            history,
            trigger: "第二问".into(),
            follow_up: false,
        };
        let m = SiliconFlowLlm::messages(&r, "风格");
        assert_eq!(m[0]["role"], "system");
        assert!(m[0]["content"].as_str().unwrap().starts_with("风格\n"));
        let roles: Vec<&str> = m.as_array().unwrap().iter().map(|x| x["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["system", "user", "assistant", "user", "user"]);
        assert_eq!(m[4]["content"], "第二问");
    }

    #[test]
    fn handles_empty_initiative_trigger() {
        let r = LlmRequest {
            system: String::new(),
            action: Action::Respond,
            history: vec![],
            trigger: String::new(),
            follow_up: false,
        };
        let m = SiliconFlowLlm::messages(&r, "");
        assert!(!m[1]["content"].as_str().unwrap().is_empty());
    }

    #[test]
    fn missing_key_is_reported() {
        let cfg = LlmConfig { provider: "siliconflow".into(), api_key_file: None, ..Default::default() };
        let saved = std::env::var("SILICONFLOW_API_KEY").ok();
        let had_key = saved.is_some();
        unsafe { std::env::remove_var("SILICONFLOW_API_KEY") };
        let err = SiliconFlowLlm::new(cfg).err().map(|e| e.to_string());
        if let Some(k) = saved {
            unsafe { std::env::set_var("SILICONFLOW_API_KEY", k) };
        }
        if had_key {
            assert!(err.is_none(), "已有密钥时不应报错：{err:?}");
        } else {
            assert!(err.unwrap_or_default().contains("缺少 SiliconFlow API Key"));
        }
    }
}
