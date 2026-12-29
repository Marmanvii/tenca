//! Shared OpenAI-compatible chat completions transport.

use crate::config::SummaryConfig;
use crate::tr;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LlmError {
    Transport,
    Http { status: u16, detail: String },
    InvalidJson,
    MissingContent,
    EmptyContent,
}

pub fn error_detail(text: &str) -> String {
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(text) {
        if let Some(message) = json["error"]["message"].as_str() {
            return message.to_string();
        }
        if let Some(message) = json["error"].as_str() {
            return message.to_string();
        }
        if let Some(message) = json["message"].as_str() {
            return message.to_string();
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return tr!("empty response");
    }
    trimmed.chars().take(300).collect()
}

pub fn endpoint(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    }
}

pub fn chat_completion(
    settings: &SummaryConfig,
    messages: &[serde_json::Value],
    temperature: f32,
) -> Result<String, LlmError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .into();

    let body = serde_json::json!({
        "model": settings.model.trim(),
        "temperature": temperature,
        "messages": messages,
    });
    let payload = serde_json::to_vec(&body).map_err(|_| LlmError::InvalidJson)?;

    let key = settings.api_key.trim();
    let mut request = agent
        .post(&endpoint(&settings.base_url))
        .header("Content-Type", "application/json")
        .header("X-Title", "Tenca");
    if !key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }

    let mut response = request.send(&payload).map_err(|_| LlmError::Transport)?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(LlmError::Http {
            status,
            detail: error_detail(&text),
        });
    }

    let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| LlmError::InvalidJson)?;
    let content = json["choices"][0]["message"]["content"]
        .as_str()
        .ok_or(LlmError::MissingContent)?
        .trim()
        .to_string();
    if content.is_empty() {
        return Err(LlmError::EmptyContent);
    }
    Ok(content)
}

#[cfg(test)]
mod tests;
