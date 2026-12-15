//! Talks to stt-bridge over its OpenAI-compatible route.

use anyhow::{Context, Result};
use std::time::Duration;

pub const DEFAULT_BASE: &str = "http://127.0.0.1:8477/v1";

fn agent() -> ureq::Agent {
    agent_with_timeout(Duration::from_secs(90))
}

fn agent_with_timeout(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(5)))
        .build()
        .into()
}

pub fn transcribe(wav: &[u8], base: &str) -> Result<String> {
    transcribe_with_timeout(wav, base, Duration::from_secs(90))
}

/// Same as `transcribe`, with a longer request budget for the first request
/// that makes the engine download and load its model.
pub fn transcribe_with_timeout(wav: &[u8], base: &str, timeout: Duration) -> Result<String> {
    const BOUNDARY: &str = "----tenca-boundary";
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"clip.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    body.extend_from_slice(
        format!(
            "\r\n--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\ntenca\r\n\
             --{BOUNDARY}--\r\n"
        )
        .as_bytes(),
    );

    let response = agent_with_timeout(timeout)
        .post(&format!("{}/audio/transcriptions", base.trim_end_matches('/')))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .send(&body)
        .context("bridge request failed")?;
    let json: serde_json::Value = response.into_body().read_json().context("bridge json")?;
    Ok(json["text"].as_str().unwrap_or_default().to_string())
}

/// One transcript per channel, in file order.
pub fn listen_channels(wav: &[u8], base: &str) -> Result<Vec<String>> {
    let response = agent()
        .post(&format!("{}/listen", base.trim_end_matches('/')))
        .header("Content-Type", "audio/wav")
        .send(wav)
        .context("bridge request failed")?;
    let json: serde_json::Value = response.into_body().read_json().context("bridge json")?;
    let channels = json["results"]["channels"]
        .as_array()
        .context("bridge response has no channels")?;
    Ok(channels
        .iter()
        .map(|channel| {
            channel["alternatives"][0]["transcript"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect())
}

pub fn health(base: &str) -> Result<serde_json::Value> {
    let response = agent()
        .get(&format!("{}/health", base.trim_end_matches("/v1")))
        .call()
        .context("bridge unreachable")?;
    Ok(response.into_body().read_json()?)
}
