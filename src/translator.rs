use crate::db::settings::EngineSettings;
use crate::error::{AppError, Result};
use crate::prompt::ChatMessage;
use crate::timefmt::now_ms;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const TRANSLATE_TIMEOUT_MS: u64 = 60_000;
pub const TRANSLATE_FIRST_TOKEN_MS: u64 = 30_000;

#[derive(Debug, Clone)]
pub struct TranslateResult {
    pub text: String,
    pub model: String,
    pub latency_ms: i64,
}

#[derive(Debug, Clone)]
pub struct EngineTestResult {
    pub ok: bool,
    pub latency_ms: i64,
    pub message: String,
    pub model: Option<String>,
    pub sample: Option<String>,
}

pub fn endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

#[cfg(windows)]
fn agent(timeout_ms: u64) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new().timeout(Duration::from_millis(timeout_ms));
    if let Ok(connector) = native_tls::TlsConnector::new() {
        builder = builder.tls_connector(std::sync::Arc::new(connector));
    }
    builder.build()
}

#[cfg(not(windows))]
fn agent(timeout_ms: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_millis(timeout_ms))
        .build()
}

fn apply_auth(req: ureq::Request, api_key: &str) -> ureq::Request {
    let req = req.set("Content-Type", "application/json");
    if api_key.trim().is_empty() {
        req
    } else {
        req.set("Authorization", &format!("Bearer {}", api_key.trim()))
    }
}

pub fn translate_stream(
    messages: &[ChatMessage],
    engine: &EngineSettings,
    cancel: &AtomicBool,
    mut on_delta: impl FnMut(&str),
) -> Result<TranslateResult> {
    if engine.api_key.trim().is_empty() {
        return Err(AppError::new("尚未配置 API Key，请先在设置里填写"));
    }
    let url = endpoint(&engine.base_url);
    let started = now_ms();
    let body = json!({
        "model": engine.model,
        "messages": messages.iter().map(|m| json!({"role": m.role, "content": m.content})).collect::<Vec<_>>(),
        "temperature": engine.temperature,
        "max_tokens": engine.max_tokens,
        "stream": true,
    });

    let response = apply_auth(agent(TRANSLATE_TIMEOUT_MS).post(&url), &engine.api_key)
        .send_json(body)
        .map_err(|err| map_ureq(err, &url))?;

    if cancel.load(Ordering::SeqCst) {
        return Err(AppError::new("已取消"));
    }

    let mut text = String::new();
    let mut model = engine.model.clone();
    let mut saw_done = false;
    let mut saw_finish = false;
    let mut event_name = String::new();
    let reader = BufReader::new(response.into_reader());
    for line in reader.lines() {
        if cancel.load(Ordering::SeqCst) {
            return Err(AppError::new("已取消"));
        }
        let line = line.map_err(|e| AppError::new(format!("读取翻译流失败：{e}")))?;
        let line = line.trim();
        if line.is_empty() {
            event_name.clear();
            continue;
        }
        if let Some(name) = line.strip_prefix("event:") {
            event_name = name.trim().to_string();
            continue;
        }
        if !line.starts_with("data:") {
            continue;
        }
        let payload = line[5..].trim();
        if event_name.eq_ignore_ascii_case("error") {
            return Err(AppError::new(format!(
                "翻译接口返回错误：{}",
                payload_error_text(payload)
            )));
        }
        if payload == "[DONE]" {
            saw_done = true;
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<Value>(payload) else {
            continue;
        };
        if let Some(message) = error_message(&parsed) {
            return Err(AppError::new(format!("翻译接口返回错误：{message}")));
        }
        if let Some(m) = parsed.get("model").and_then(|v| v.as_str()) {
            model = m.to_string();
        }
        if parsed
            .pointer("/choices/0/finish_reason")
            .and_then(|v| v.as_str())
            .is_some()
        {
            saw_finish = true;
        }
        let delta = parsed
            .pointer("/choices/0/delta/content")
            .and_then(|v| v.as_str())
            .or_else(|| {
                parsed
                    .pointer("/choices/0/message/content")
                    .and_then(|v| v.as_str())
            })
            .unwrap_or("");
        if !delta.is_empty() {
            text.push_str(delta);
            on_delta(delta);
        }
    }

    if cancel.load(Ordering::SeqCst) {
        return Err(AppError::new("已取消"));
    }
    if !saw_done && !saw_finish {
        return Err(AppError::new("翻译流未完成，已丢弃不完整结果"));
    }
    let trimmed = text.trim().to_string();
    if trimmed.is_empty() {
        return Err(AppError::new("翻译接口返回了空内容"));
    }
    Ok(TranslateResult {
        text: trimmed,
        model,
        latency_ms: now_ms() - started,
    })
}

pub fn translate_once(
    messages: &[ChatMessage],
    engine: &EngineSettings,
) -> Result<TranslateResult> {
    let url = endpoint(&engine.base_url);
    let started = now_ms();
    let body = json!({
        "model": engine.model,
        "messages": messages.iter().map(|m| json!({"role": m.role, "content": m.content})).collect::<Vec<_>>(),
        "temperature": engine.temperature,
        "max_tokens": 64,
    });
    let response = apply_auth(agent(TRANSLATE_FIRST_TOKEN_MS).post(&url), &engine.api_key)
        .send_json(body)
        .map_err(|err| map_ureq(err, &url))?;
    let payload: Value = response
        .into_json()
        .map_err(|e| AppError::new(format!("解析翻译响应失败：{e}")))?;
    if let Some(message) = error_message(&payload) {
        return Err(AppError::new(format!("翻译接口返回错误：{message}")));
    }
    let text = payload
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if text.is_empty() {
        return Err(AppError::new("翻译接口返回了空内容"));
    }
    let model = payload
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or(&engine.model)
        .to_string();
    Ok(TranslateResult {
        text,
        model,
        latency_ms: now_ms() - started,
    })
}

pub fn test_engine_connection(engine: &EngineSettings) -> EngineTestResult {
    let started = now_ms();
    let messages = vec![
        ChatMessage {
            role: "system".into(),
            content: "Reply with the single word: ok".into(),
        },
        ChatMessage {
            role: "user".into(),
            content: "ping".into(),
        },
    ];
    match translate_once(&messages, engine) {
        Ok(result) if !result.text.trim().is_empty() => EngineTestResult {
            ok: true,
            latency_ms: now_ms() - started,
            message: format!("连接成功（{}ms）", result.latency_ms),
            model: Some(result.model),
            sample: Some(result.text.chars().take(60).collect()),
        },
        Ok(_) => EngineTestResult {
            ok: false,
            latency_ms: now_ms() - started,
            message: "翻译接口没有返回有效内容".into(),
            model: None,
            sample: None,
        },
        Err(err) => EngineTestResult {
            ok: false,
            latency_ms: now_ms() - started,
            message: err.message,
            model: None,
            sample: None,
        },
    }
}

fn payload_error_text(payload: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<Value>(payload) {
        if let Some(message) = error_message(&parsed) {
            return message;
        }
    }
    if payload.is_empty() {
        "流式响应异常结束".into()
    } else {
        payload.chars().take(200).collect()
    }
}

fn error_message(payload: &Value) -> Option<String> {
    let err = payload.get("error")?;
    if err.is_null() {
        return None;
    }
    if let Some(message) = err.get("message").and_then(|v| v.as_str()) {
        return Some(message.to_string());
    }
    if let Some(message) = err.as_str() {
        return Some(message.to_string());
    }
    Some(err.to_string())
}

fn map_ureq(err: ureq::Error, url: &str) -> AppError {
    match err {
        ureq::Error::Status(code, response) => {
            let detail = response.into_string().unwrap_or_default();
            let snippet: String = detail.chars().take(300).collect();
            AppError::new(format!("翻译接口返回 {code}：{snippet}"))
        }
        other => AppError::new(format!("无法连接翻译接口（{url}）：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_appends_chat_completions() {
        assert_eq!(
            endpoint("https://api.deepseek.com/v1/"),
            "https://api.deepseek.com/v1/chat/completions"
        );
        assert_eq!(
            endpoint("https://example.com/v1/chat/completions"),
            "https://example.com/v1/chat/completions"
        );
    }
}
