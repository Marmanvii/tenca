//! Remote transcription adapters: OpenAI compatible, OpenAI and Deepgram.

use crate::bridge::{Piece, Transcript};
use crate::errors;
use crate::tr;
use crate::config::{RemoteConfig, RemoteProvider};
use anyhow::{anyhow, Result};
use std::time::Duration;

const MULTIPART_BOUNDARY: &str = "----tenca-boundary";


mod parser;
#[cfg(test)]
mod tests;

use parser::*;

pub fn validate(base: &str, remote: &RemoteConfig) -> Result<()> {
    if base.trim().is_empty() {
        return Err(anyhow!(
            "{}",
            tr!("Set an endpoint in Settings before starting a meeting.")
        ));
    }
    if remote.provider.needs_api_key() && remote.api_key.trim().is_empty() {
        return Err(anyhow!(
            "{}",
            tr!(
                "{provider} needs an API key. Add it in Settings.",
                provider = remote.provider.label()
            )
        ));
    }
    Ok(())
}

fn service_name(provider: RemoteProvider) -> String {
    match provider {
        RemoteProvider::OpenAiCompatible => tr!("The transcription server"),
        RemoteProvider::OpenAi => "OpenAI".to_string(),
        RemoteProvider::Deepgram => "Deepgram".to_string(),
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn endpoint_suffix(provider: RemoteProvider) -> &'static str {
    match provider {
        RemoteProvider::OpenAiCompatible | RemoteProvider::OpenAi => "/audio/transcriptions",
        RemoteProvider::Deepgram => "/listen",
    }
}

fn service_base(base: &str, provider: RemoteProvider) -> String {
    let base = base.trim().trim_end_matches('/');
    let suffix = endpoint_suffix(provider);
    base.strip_suffix(suffix)
        .unwrap_or(base)
        .trim_end_matches('/')
        .to_string()
}

fn endpoint(base: &str, provider: RemoteProvider) -> String {
    format!(
        "{}{}",
        service_base(base, provider),
        endpoint_suffix(provider)
    )
}

fn models_url(base: &str, provider: RemoteProvider) -> String {
    format!("{}/models", service_base(base, provider))
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn error_detail(text: &str) -> String {
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(text) {
        if let Some(message) = json["error"]["message"].as_str() {
            return message.to_string();
        }
        if let Some(message) = json["error"].as_str() {
            return message.to_string();
        }
        if let Some(message) = json["err_msg"].as_str() {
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

fn auth_header(provider: RemoteProvider, key: &str) -> Option<String> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some(match provider {
        RemoteProvider::Deepgram => format!("Token {key}"),
        RemoteProvider::OpenAi | RemoteProvider::OpenAiCompatible => format!("Bearer {key}"),
    })
}

fn response_text(response: &mut ureq::http::Response<ureq::Body>) -> (u16, String) {
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    (status, text)
}

/// Checks that the endpoint answers and accepts the configured credentials.
pub fn check(base: &str, remote: &RemoteConfig) -> Result<()> {
    validate(base, remote)?;
    let provider = remote.provider;
    let mut request = agent(Duration::from_secs(6))
        .get(&models_url(base, provider));
    if let Some(auth) = auth_header(provider, &remote.api_key) {
        request = request.header("Authorization", &auth);
    }
    let service = service_name(provider);
    let mut response = request.call().map_err(|_| {
        anyhow!(
            "{}",
            tr!(
                "{service} didn't answer. Check the endpoint URL and your internet connection.",
                service = service
            )
        )
    })?;
    let (status, text) = response_text(&mut response);
    if !(200..300).contains(&status) {
        return Err(anyhow!(
            "{}",
            errors::http_status_message(&service, status, &error_detail(&text))
        ));
    }
    Ok(())
}

/// Sends one 16 kHz mono WAV clip and returns the transcript.
pub fn transcribe(wav: &[u8], base: &str, remote: &RemoteConfig) -> Result<String> {
    Ok(transcribe_rich(wav, base, remote, false)?.text)
}

/// Transcribes one clip, optionally asking a provider for speaker labels.
pub fn transcribe_rich(
    wav: &[u8],
    base: &str,
    remote: &RemoteConfig,
    diarize: bool,
) -> Result<Transcript> {
    validate(base, remote)?;
    let provider = remote.provider;
    let service = service_name(provider);
    let url = endpoint(base, provider);
    let model = remote.model_name();
    let language = remote.language_code();

    match provider {
        RemoteProvider::OpenAiCompatible | RemoteProvider::OpenAi => {
            let mut fields = vec![("model", model)];
            if let Some(language) = language {
                fields.push(("language", language));
            }
            let body = multipart_wav(wav, &fields);
            let mut request = agent(Duration::from_secs(90))
                .post(&url)
                .header(
                    "Content-Type",
                    &format!("multipart/form-data; boundary={MULTIPART_BOUNDARY}"),
                );
            if let Some(auth) = auth_header(provider, &remote.api_key) {
                request = request.header("Authorization", &auth);
            }
            let mut response = request.send(&body).map_err(|_| {
                anyhow!(
                    "{}",
                    tr!(
                        "{service} didn't answer. Check your internet connection and try again.",
                        service = service
                    )
                )
            })?;
            let (status, text) = response_text(&mut response);
            if !(200..300).contains(&status) {
                return Err(anyhow!(
                    "{}",
                    errors::http_status_message(&service, status, &error_detail(&text))
                ));
            }
            let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
                anyhow!(
                    "{}",
                    tr!(
                        "{service} returned a response Tenca couldn't read.",
                        service = service
                    )
                )
            })?;
            Ok(parse_openai_transcript(&json))
        }
        RemoteProvider::Deepgram => {
            let mut query = vec![format!("model={}", percent_encode(model))];
            if let Some(language) = language {
                query.push(format!("language={}", percent_encode(language)));
            }
            if diarize {
                query.push("diarize=true".to_string());
            }
            let request_url = format!("{url}?{}", query.join("&"));
            let mut request = agent(Duration::from_secs(90))
                .post(&request_url)
                .header("Content-Type", "audio/wav");
            if let Some(auth) = auth_header(provider, &remote.api_key) {
                request = request.header("Authorization", &auth);
            }
            let mut response = request.send(wav).map_err(|_| {
                anyhow!(
                    "{}",
                    tr!(
                        "{service} didn't answer. Check your internet connection and try again.",
                        service = service
                    )
                )
            })?;
            let (status, text) = response_text(&mut response);
            if !(200..300).contains(&status) {
                return Err(anyhow!(
                    "{}",
                    errors::http_status_message(&service, status, &error_detail(&text))
                ));
            }
            let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
                anyhow!(
                    "{}",
                    tr!(
                        "{service} returned a response Tenca couldn't read.",
                        service = service
                    )
                )
            })?;
            parse_deepgram_transcript(&json, diarize)
        }
    }
}
