//! Talks to stt-bridge over its OpenAI-compatible route.

use crate::tr;
use anyhow::{anyhow, Result};
use std::time::Duration;

pub const DEFAULT_BASE: &str = "http://127.0.0.1:8477/v1";

fn agent() -> ureq::Agent {
    agent_with_timeout(Duration::from_secs(90))
}

fn agent_with_timeout(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build()
        .into()
}

fn error_detail(text: &str) -> String {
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
        tr!("empty response")
    } else {
        trimmed.chars().take(300).collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub start: f64,
    pub end: f64,
    pub speaker: Option<usize>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    pub text: String,
    /// Timestamped pieces relative to the clip; speaker is a local index.
    pub pieces: Vec<Piece>,
}

pub fn transcribe(wav: &[u8], base: &str) -> Result<String> {
    transcribe_with_timeout(wav, base, Duration::from_secs(90))
}

/// Same as `transcribe`, with a longer request budget for the first request
/// that makes the engine download and load its model.
pub fn transcribe_with_timeout(wav: &[u8], base: &str, timeout: Duration) -> Result<String> {
    Ok(request(wav, base, timeout, None, false)?.text)
}

/// Transcribe one clip, optionally asking the local engine for speaker turns.
pub fn transcribe_rich(
    wav: &[u8],
    base: &str,
    timeout: Duration,
    session: Option<&str>,
    diarize: bool,
) -> Result<Transcript> {
    request(wav, base, timeout, session, diarize)
}

fn request(
    wav: &[u8],
    base: &str,
    timeout: Duration,
    session: Option<&str>,
    diarize: bool,
) -> Result<Transcript> {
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
    for (name, value) in [
        ("model", "tenca".to_string()),
        (
            "diarize",
            if diarize {
                "1".to_string()
            } else {
                "0".to_string()
            },
        ),
        (
            "session",
            session
                .unwrap_or_default()
                .chars()
                .filter(|c| !matches!(c, '\r' | '\n' | '"'))
                .collect(),
        ),
    ] {
        if name == "session" && value.is_empty() {
            continue;
        }
        body.extend_from_slice(
            format!(
                "\r\n--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());

    let mut response = agent_with_timeout(timeout)
        .post(&format!("{}/audio/transcriptions", base.trim_end_matches('/')))
        .header(
            "Content-Type",
            &format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .send(&body)
        .map_err(|_| {
            anyhow!(
                "{}",
                tr!("The local transcription engine didn't answer. Check that it is running, then try again.")
            )
        })?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(anyhow!(
            "{}",
            tr!(
                "The local engine couldn't transcribe this clip (HTTP {status}): {detail}.",
                status = status,
                detail = error_detail(&text)
            )
        ));
    }
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
        anyhow!(
            "{}",
            tr!("The local engine returned a response Tenca couldn't read.")
        )
    })?;
    Ok(parse_transcript_json(&json))
}

pub fn parse_transcript_json(json: &serde_json::Value) -> Transcript {
    let mut pieces = Vec::new();
    if let Some(segments) = json["segments"].as_array() {
        for segment in segments {
            let text = segment["text"].as_str().unwrap_or_default().trim();
            if text.is_empty() {
                continue;
            }
            pieces.push(Piece {
                start: segment["start"].as_f64().unwrap_or(0.0),
                end: segment["end"].as_f64().unwrap_or(0.0),
                speaker: segment["speaker"]
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok()),
                text: text.to_string(),
            });
        }
    }
    let mut text = json["text"].as_str().unwrap_or_default().trim().to_string();
    if text.is_empty() && !pieces.is_empty() {
        text = pieces
            .iter()
            .map(|piece| piece.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
    }
    if pieces.is_empty() && !text.is_empty() {
        pieces.push(Piece {
            start: 0.0,
            end: 0.0,
            speaker: None,
            text: text.clone(),
        });
    }
    Transcript { text, pieces }
}

/// One transcript per channel, in file order.
pub fn listen_channels(wav: &[u8], base: &str) -> Result<Vec<String>> {
    let mut response = agent()
        .post(&format!("{}/listen", base.trim_end_matches('/')))
        .header("Content-Type", "audio/wav")
        .send(wav)
        .map_err(|_| {
            anyhow!(
                "{}",
                tr!("The local transcription engine didn't answer. Check that it is running, then try again.")
            )
        })?;
    let status = response.status().as_u16();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(anyhow!(
            "{}",
            tr!(
                "The local engine couldn't transcribe this clip (HTTP {status}): {detail}.",
                status = status,
                detail = error_detail(&text)
            )
        ));
    }
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
        anyhow!(
            "{}",
            tr!("The local engine returned a response Tenca couldn't read.")
        )
    })?;
    let channels = json["results"]["channels"].as_array().ok_or_else(|| {
        anyhow!(
            "{}",
            tr!("The local engine returned a response without channels.")
        )
    })?;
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
        .map_err(|_| anyhow!("{}", tr!("The local transcription engine didn't answer.")))?;
    response.into_body().read_json().map_err(|_| {
        anyhow!(
            "{}",
            tr!("The local engine returned a health response Tenca couldn't read.")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_speaker_pieces_and_falls_back_to_text() {
        let json = serde_json::json!({
            "text": "hello world",
            "segments": [
                {"start": 0.2, "end": 1.4, "text": "hello", "speaker": 0},
                {"start": 1.4, "end": 2.8, "text": "world", "speaker": 2}
            ]
        });
        let transcript = parse_transcript_json(&json);
        assert_eq!(transcript.text, "hello world");
        assert_eq!(transcript.pieces.len(), 2);
        assert_eq!(transcript.pieces[0].speaker, Some(0));
        assert_eq!(transcript.pieces[1].start, 1.4);
        assert_eq!(transcript.pieces[1].speaker, Some(2));

        let plain = parse_transcript_json(&serde_json::json!({"text": "just text"}));
        assert_eq!(plain.text, "just text");
        assert_eq!(plain.pieces.len(), 1);
        assert_eq!(plain.pieces[0].speaker, None);
    }
}
