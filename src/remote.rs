//! Remote transcription adapters: OpenAI compatible, OpenAI and Deepgram.

use crate::bridge::{Piece, Transcript};
use crate::errors;
use crate::config::{RemoteConfig, RemoteProvider};
use anyhow::{anyhow, Result};
use std::time::Duration;

const MULTIPART_BOUNDARY: &str = "----tenca-boundary";

pub fn validate(base: &str, remote: &RemoteConfig) -> Result<()> {
    if base.trim().is_empty() {
        return Err(anyhow!(
            "Set an endpoint in Settings before starting a meeting."
        ));
    }
    if remote.provider.needs_api_key() && remote.api_key.trim().is_empty() {
        return Err(anyhow!(
            "{} needs an API key. Add it in Settings.",
            remote.provider.label()
        ));
    }
    Ok(())
}

fn service_name(provider: RemoteProvider) -> &'static str {
    match provider {
        RemoteProvider::OpenAiCompatible => "The transcription server",
        RemoteProvider::OpenAi => "OpenAI",
        RemoteProvider::Deepgram => "Deepgram",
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
        return "empty response".to_string();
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
            "{service} didn't answer. Check the endpoint URL and your internet connection."
        )
    })?;
    let (status, text) = response_text(&mut response);
    if !(200..300).contains(&status) {
        return Err(anyhow!(
            "{}",
            errors::http_status_message(service, status, &error_detail(&text))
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
                anyhow!("{service} didn't answer. Check your internet connection and try again.")
            })?;
            let (status, text) = response_text(&mut response);
            if !(200..300).contains(&status) {
                return Err(anyhow!(
                    "{}",
                    errors::http_status_message(service, status, &error_detail(&text))
                ));
            }
            let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
                anyhow!("{service} returned a response Tenca couldn't read.")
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
                anyhow!("{service} didn't answer. Check your internet connection and try again.")
            })?;
            let (status, text) = response_text(&mut response);
            if !(200..300).contains(&status) {
                return Err(anyhow!(
                    "{}",
                    errors::http_status_message(service, status, &error_detail(&text))
                ));
            }
            let json: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
                anyhow!("{service} returned a response Tenca couldn't read.")
            })?;
            parse_deepgram_transcript(&json, diarize)
        }
    }
}

fn parse_openai_transcript(json: &serde_json::Value) -> Transcript {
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

fn parse_deepgram_transcript(json: &serde_json::Value, diarize: bool) -> Result<Transcript> {
    let alternative = &json["results"]["channels"][0]["alternatives"][0];
    let text = alternative["transcript"]
        .as_str()
        .ok_or_else(|| anyhow!("Deepgram returned a response without a transcript."))?
        .trim()
        .to_string();
    let mut pieces = Vec::new();
    if diarize {
        if let Some(words) = alternative["words"].as_array() {
            let mut group: Vec<&serde_json::Value> = Vec::new();
            let mut speaker: Option<usize> = None;
            let mut flush = |group: &mut Vec<&serde_json::Value>, speaker: Option<usize>| {
                if group.is_empty() {
                    return;
                }
                let text = deepgram_words_text(group);
                if !text.is_empty() {
                    let start = group[0]["start"].as_f64().unwrap_or(0.0);
                    let end = group[group.len() - 1]["end"].as_f64().unwrap_or(start);
                    pieces.push(Piece {
                        start,
                        end,
                        speaker,
                        text,
                    });
                }
                group.clear();
            };
            for word in words {
                let next_speaker = word["speaker"]
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok());
                if !group.is_empty() && next_speaker != speaker {
                    flush(&mut group, speaker);
                }
                speaker = next_speaker;
                group.push(word);
            }
            flush(&mut group, speaker);
        }
    }
    if pieces.is_empty() && !text.is_empty() {
        pieces.push(Piece {
            start: 0.0,
            end: 0.0,
            speaker: None,
            text: text.clone(),
        });
    }
    Ok(Transcript { text, pieces })
}

fn deepgram_words_text(words: &[&serde_json::Value]) -> String {
    let mut out = String::new();
    for word in words {
        let value = word["punctuated_word"]
            .as_str()
            .or_else(|| word["word"].as_str())
            .unwrap_or_default()
            .trim();
        if value.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str(value);
        } else if value.starts_with([',', '.', '!', '?', ';', ':']) {
            out.push_str(value);
        } else {
            out.push(' ');
            out.push_str(value);
        }
    }
    out
}

fn multipart_wav(wav: &[u8], fields: &[(&str, &str)]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(
        format!(
            "--{MULTIPART_BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"clip.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav);
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "\r\n--{MULTIPART_BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(format!("\r\n--{MULTIPART_BOUNDARY}--\r\n").as_bytes());
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn read_request(stream: &mut std::net::TcpStream) -> (String, Vec<u8>) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0, "client closed before headers");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let length: usize = headers
            .to_lowercase()
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0);
        while buf.len() < header_end + length {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&chunk[..n]);
        }
        (headers, buf[header_end..header_end + length].to_vec())
    }

    fn mock_server(status: u16, body: &'static str) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (headers, request_body) = read_request(&mut stream);
            write!(
                stream,
                "HTTP/1.1 {status} TEST\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            (headers, request_body)
        });
        (format!("http://{addr}/v1"), handle)
    }

    #[test]
    fn missing_credentials_are_rejected_before_any_request() {
        let remote = RemoteConfig {
            provider: RemoteProvider::OpenAi,
            api_key: String::new(),
            ..RemoteConfig::default()
        };
        assert!(validate("https://api.openai.com/v1", &remote).is_err());
        let remote = RemoteConfig { provider: RemoteProvider::Deepgram, ..remote };
        assert!(validate("https://api.deepgram.com/v1", &remote).is_err());
        assert!(validate("", &RemoteConfig::default()).is_err());
        assert!(validate("http://127.0.0.1:8477/v1", &RemoteConfig::default()).is_ok());
    }

    #[test]
    fn openai_posts_multipart_with_bearer_token() {
        let (base, handle) = mock_server(200, r#"{"text":"hola mundo"}"#);
        let remote = RemoteConfig {
            provider: RemoteProvider::OpenAi,
            api_key: "sk-test".to_string(),
            model: "gpt-4o-mini-transcribe".to_string(),
            language: "es".to_string(),
        };
        let text = transcribe(b"RIFFwav", &base, &remote).unwrap();
        assert_eq!(text, "hola mundo");
        let (headers, body) = handle.join().unwrap();
        let headers_lower = headers.to_lowercase();
        assert!(headers_lower.starts_with("post /v1/audio/transcriptions "), "{headers}");
        assert!(headers_lower.contains("authorization: bearer sk-test"), "{headers}");
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("name=\"model\"\r\n\r\ngpt-4o-mini-transcribe"), "{body}");
        assert!(body.contains("name=\"language\"\r\n\r\nes"), "{body}");
        assert!(body.contains("name=\"file\"; filename=\"clip.wav\""), "{body}");
    }

    #[test]
    fn deepgram_posts_raw_wav_with_token_and_query() {
        let (base, handle) = mock_server(
            200,
            r#"{"results":{"channels":[{"alternatives":[{"transcript":"buenos dias"}]}]}}"#,
        );
        let remote = RemoteConfig {
            provider: RemoteProvider::Deepgram,
            api_key: "dg-key".to_string(),
            model: String::new(),
            language: "es".to_string(),
        };
        let text = transcribe(b"RIFFwav", &base, &remote).unwrap();
        assert_eq!(text, "buenos dias");
        let (headers, body) = handle.join().unwrap();
        let headers_lower = headers.to_lowercase();
        assert!(headers_lower.starts_with("post /v1/listen?model=nova-3&language=es "), "{headers}");
        assert!(headers_lower.contains("authorization: token dg-key"), "{headers}");
        assert!(headers_lower.contains("content-type: audio/wav"), "{headers}");
        assert_eq!(body, b"RIFFwav");
    }

    #[test]
    fn compatible_skips_auth_and_language_when_empty() {
        let (base, handle) = mock_server(200, r#"{"text":"ok"}"#);
        let remote = RemoteConfig::default();
        let text = transcribe(b"wav", &base, &remote).unwrap();
        assert_eq!(text, "ok");
        let (headers, body) = handle.join().unwrap();
        let headers_lower = headers.to_lowercase();
        assert!(headers_lower.starts_with("post /v1/audio/transcriptions "), "{headers}");
        assert!(!headers_lower.contains("authorization:"), "{headers}");
        let body = String::from_utf8_lossy(&body);
        assert!(body.contains("name=\"model\"\r\n\r\ntenca"), "{body}");
        assert!(!body.contains("name=\"language\""), "{body}");
    }

    #[test]
    fn provider_errors_surface_the_response_message() {
        let (base, handle) = mock_server(401, r#"{"error":{"message":"Incorrect API key"}}"#);
        let remote = RemoteConfig {
            provider: RemoteProvider::OpenAi,
            api_key: "bad".to_string(),
            ..RemoteConfig::default()
        };
        let err = transcribe(b"wav", &base, &remote).unwrap_err().to_string();
        assert!(err.contains("HTTP 401"), "{err}");
        assert!(err.contains("Incorrect API key"), "{err}");
        handle.join().unwrap();
    }

    #[test]
    fn deepgram_errors_surface_err_msg() {
        let (base, handle) = mock_server(403, r#"{"err_msg":"Invalid credentials"}"#);
        let remote = RemoteConfig {
            provider: RemoteProvider::Deepgram,
            api_key: "bad".to_string(),
            ..RemoteConfig::default()
        };
        let err = transcribe(b"wav", &base, &remote).unwrap_err().to_string();
        assert!(err.contains("Invalid credentials"), "{err}");
        handle.join().unwrap();
    }

    #[test]
    fn check_authorizes_models_request() {
        let (base, handle) = mock_server(200, r#"{"data":[]}"#);
        let remote = RemoteConfig {
            provider: RemoteProvider::Deepgram,
            api_key: "dg-key".to_string(),
            ..RemoteConfig::default()
        };
        check(&base, &remote).unwrap();
        let (headers, _) = handle.join().unwrap();
        let headers_lower = headers.to_lowercase();
        assert!(headers_lower.starts_with("get /v1/models "), "{headers}");
        assert!(headers_lower.contains("authorization: token dg-key"), "{headers}");
    }

    #[test]
    fn deepgram_diarization_round_trips_speaker_turns() {
        let (base, handle) = mock_server(
            200,
            r#"{"results":{"channels":[{"alternatives":[{"transcript":"hello there. general kenobi.","words":[
                {"word":"hello","punctuated_word":"Hello","start":0.1,"end":0.5,"speaker":0},
                {"word":"there","punctuated_word":"there.","start":0.5,"end":0.9,"speaker":0},
                {"word":"general","punctuated_word":"General","start":1.2,"end":1.5,"speaker":1},
                {"word":"kenobi","punctuated_word":"Kenobi.","start":1.5,"end":2.0,"speaker":1}
            ]}]}]}}"#,
        );
        let remote = RemoteConfig {
            provider: RemoteProvider::Deepgram,
            api_key: "dg-key".to_string(),
            model: "nova-3".to_string(),
            language: "en".to_string(),
        };
        let transcript = transcribe_rich(b"RIFFwav", &base, &remote, true).unwrap();
        assert_eq!(transcript.pieces.len(), 2);
        assert_eq!(transcript.pieces[0].speaker, Some(0));
        assert_eq!(transcript.pieces[0].text, "Hello there.");
        assert_eq!(transcript.pieces[1].speaker, Some(1));
        assert_eq!(transcript.pieces[1].start, 1.2);
        let (headers, _) = handle.join().unwrap();
        assert!(
            headers.to_lowercase().starts_with("post /v1/listen?model=nova-3&language=en&diarize=true "),
            "{headers}"
        );
    }

    #[test]
    fn endpoints_strip_a_supplied_full_path() {
        assert_eq!(
            endpoint("https://api.openai.com/v1", RemoteProvider::OpenAi),
            "https://api.openai.com/v1/audio/transcriptions"
        );
        assert_eq!(
            endpoint(
                "https://api.openai.com/v1/audio/transcriptions",
                RemoteProvider::OpenAi
            ),
            "https://api.openai.com/v1/audio/transcriptions"
        );
        assert_eq!(
            endpoint("https://api.deepgram.com/v1/", RemoteProvider::Deepgram),
            "https://api.deepgram.com/v1/listen"
        );
        assert_eq!(
            models_url("https://api.deepgram.com/v1/listen", RemoteProvider::Deepgram),
            "https://api.deepgram.com/v1/models"
        );
    }
}
