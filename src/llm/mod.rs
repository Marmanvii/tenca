//! Shared OpenAI-compatible chat completions transport.

use crate::config::SummaryConfig;
use crate::tr;
use std::io::{BufRead, BufReader};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LlmError {
    Transport,
    Http { status: u16, detail: String },
    InvalidJson,
    MissingContent,
    EmptyContent,
    Incomplete,
    Provider { detail: String },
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

pub fn models_endpoint(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with("/models") {
        return base.to_string();
    }
    let base = base
        .strip_suffix("/chat/completions")
        .unwrap_or(base);
    format!("{base}/models")
}

pub fn list_models(base_url: &str, api_key: &str) -> Result<Vec<String>, LlmError> {
    let base = base_url.trim();
    if base.is_empty() {
        return Ok(Vec::new());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .into();
    let key = api_key.trim();
    let mut request = agent
        .get(&models_endpoint(base))
        .header("X-Title", "Tenca");
    if !key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }
    let mut response = request.call().map_err(|_| LlmError::Transport)?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(LlmError::Http {
            status,
            detail: error_detail(&text),
        });
    }
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| LlmError::InvalidJson)?;
    let mut models: Vec<String> = json["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| model["id"].as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect();
    models.sort_by_key(|id| id.to_lowercase());
    models.dedup();
    Ok(models)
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

pub fn chat_completion_stream<F>(
    settings: &SummaryConfig,
    messages: &[serde_json::Value],
    temperature: f32,
    mut on_delta: F,
) -> Result<String, LlmError>
where
    F: FnMut(&str),
{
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
        "stream": true,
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
    if !(200..300).contains(&status) {
        let text = response.body_mut().read_to_string().unwrap_or_default();
        return Err(LlmError::Http {
            status,
            detail: error_detail(&text),
        });
    }

    let mut reader = BufReader::new(
        response
            .body_mut()
            .with_config()
            .limit(10 * 1024 * 1024)
            .reader(),
    );
    let mut content = String::new();
    let mut raw = String::new();
    let mut saw_sse = false;
    let mut saw_terminal = false;
    let mut saw_content_field = false;
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).map_err(|_| LlmError::Transport)?;
        if read == 0 {
            break;
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() || trimmed.starts_with(':') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("data:") {
            saw_sse = true;
            let data = rest.trim_start();
            if data == "[DONE]" {
                saw_terminal = true;
                break;
            }
            if data.is_empty() {
                continue;
            }
            let value: serde_json::Value =
                serde_json::from_str(data).map_err(|_| LlmError::InvalidJson)?;
            if !value["error"].is_null() {
                return Err(LlmError::Provider {
                    detail: error_detail(data),
                });
            }
            let choice = &value["choices"][0];
            if !choice["finish_reason"].is_null() || !value["finish_reason"].is_null() {
                saw_terminal = true;
            }
            let delta = choice["delta"]["content"]
                .as_str()
                .or_else(|| choice["message"]["content"].as_str());
            if let Some(delta) = delta {
                saw_content_field = true;
                if !delta.is_empty() {
                    content.push_str(delta);
                    on_delta(delta);
                }
            }
        } else {
            raw.push_str(trimmed);
            raw.push('\n');
        }
    }

    if !saw_sse {
        let json: serde_json::Value =
            serde_json::from_str(&raw).map_err(|_| LlmError::InvalidJson)?;
        let text = json["choices"][0]["message"]["content"]
            .as_str()
            .ok_or(LlmError::MissingContent)?
            .trim()
            .to_string();
        if text.is_empty() {
            return Err(LlmError::EmptyContent);
        }
        on_delta(&text);
        return Ok(text);
    }

    if !saw_terminal {
        return Err(LlmError::Incomplete);
    }
    let content = content.trim().to_string();
    if content.is_empty() {
        return Err(if saw_content_field {
            LlmError::EmptyContent
        } else {
            LlmError::MissingContent
        });
    }
    Ok(content)
}

#[cfg(test)]
mod tests;
