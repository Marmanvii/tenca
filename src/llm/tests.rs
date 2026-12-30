use super::*;

use crate::config::SummaryConfig;
use std::io::{Read, Write};
use std::net::TcpListener;

fn mock_server(status: u16, body: &'static str) -> (SummaryConfig, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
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
        let headers = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
        let length: usize = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0);
        while buf.len() < header_end + length {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&chunk[..n]);
        }
        write!(
            stream,
            "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let settings = SummaryConfig {
        base_url: format!("http://{addr}/v1"),
        model: "test/model".to_string(),
        api_key: "test-key".to_string(),
        ..SummaryConfig::default()
    };
    (settings, server)
}

fn mock_sse_server(body: &'static str) -> (SummaryConfig, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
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
        let headers = String::from_utf8_lossy(&buf[..header_end]).to_lowercase();
        let length: usize = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0);
        while buf.len() < header_end + length {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&chunk[..n]);
        }
        let request = String::from_utf8_lossy(&buf).to_string();
        assert!(request.contains("\"stream\":true"), "{request}");
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
        )
        .unwrap();
    });
    let settings = SummaryConfig {
        base_url: format!("http://{addr}/v1"),
        model: "test/model".to_string(),
        api_key: "test-key".to_string(),
        ..SummaryConfig::default()
    };
    (settings, server)
}

#[test]
fn endpoint_accepts_base_urls_and_full_paths() {
    assert_eq!(
        endpoint("http://127.0.0.1:11434/v1/"),
        "http://127.0.0.1:11434/v1/chat/completions"
    );
    assert_eq!(
        endpoint("https://openrouter.ai/api/v1/chat/completions"),
        "https://openrouter.ai/api/v1/chat/completions"
    );
}

#[test]
fn models_endpoint_accepts_base_urls_and_full_paths() {
    assert_eq!(
        models_endpoint("http://127.0.0.1:11434/v1/"),
        "http://127.0.0.1:11434/v1/models"
    );
    assert_eq!(
        models_endpoint("https://openrouter.ai/api/v1/chat/completions"),
        "https://openrouter.ai/api/v1/models"
    );
    assert_eq!(
        models_endpoint("https://example.com/v1/models"),
        "https://example.com/v1/models"
    );
}

#[test]
fn list_models_returns_sorted_ids() {
    let body = r#"{"data":[{"id":"b-model"},{"id":"a-model"},{"id":"a-model"}]}"#;
    let (settings, server) = mock_server(200, body);
    let models = list_models(&settings.base_url, &settings.api_key).unwrap();
    assert_eq!(models, vec!["a-model", "b-model"]);
    server.join().unwrap();
}

#[test]
fn chat_completion_returns_trimmed_content() {
    let body = r#"{"choices":[{"message":{"content":"  Hello there.  "}}]}"#;
    let (settings, server) = mock_server(200, body);
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    let answer = chat_completion(&settings, &messages, 0.2).unwrap();
    assert_eq!(answer, "Hello there.");
    server.join().unwrap();
}

#[test]
fn chat_completion_maps_http_failures() {
    let body = r#"{"error":{"message":"Incorrect API key"}}"#;
    let (settings, server) = mock_server(401, body);
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    let error = chat_completion(&settings, &messages, 0.2).unwrap_err();
    assert_eq!(
        error,
        LlmError::Http {
            status: 401,
            detail: "Incorrect API key".to_string(),
        }
    );
    server.join().unwrap();
}

#[test]
fn chat_completion_distinguishes_bad_and_empty_responses() {
    let (settings, server) = mock_server(200, "not json");
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    assert_eq!(
        chat_completion(&settings, &messages, 0.2).unwrap_err(),
        LlmError::InvalidJson
    );
    server.join().unwrap();

    let (settings, server) = mock_server(200, r#"{"choices":[]}"#);
    assert_eq!(
        chat_completion(&settings, &messages, 0.2).unwrap_err(),
        LlmError::MissingContent
    );
    server.join().unwrap();

    let (settings, server) = mock_server(200, r#"{"choices":[{"message":{"content":"   "}}]}"#);
    assert_eq!(
        chat_completion(&settings, &messages, 0.2).unwrap_err(),
        LlmError::EmptyContent
    );
    server.join().unwrap();
}

#[test]
fn chat_completion_stream_emits_sse_deltas_and_returns_content() {
    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Freeze \"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"hiring.\"}}]}\n\n",
        "data: [DONE]\n\n"
    );
    let (settings, server) = mock_sse_server(body);
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    let mut chunks = Vec::new();
    let answer = chat_completion_stream(&settings, &messages, 0.2, |delta| {
        chunks.push(delta.to_string());
    })
    .unwrap();
    assert_eq!(answer, "Freeze hiring.");
    assert_eq!(chunks, vec!["Freeze ", "hiring."]);
    server.join().unwrap();
}

#[test]
fn chat_completion_stream_accepts_finish_reason_without_done() {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Done\"},\"finish_reason\":\"stop\"}]}\n\n";
    let (settings, server) = mock_sse_server(body);
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    let mut chunks = Vec::new();
    let answer = chat_completion_stream(&settings, &messages, 0.2, |delta| {
        chunks.push(delta.to_string());
    })
    .unwrap();
    assert_eq!(answer, "Done");
    assert_eq!(chunks, vec!["Done"]);
    server.join().unwrap();
}

#[test]
fn chat_completion_stream_rejects_unfinished_stream() {
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"}}]}\n\n";
    let (settings, server) = mock_sse_server(body);
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    let mut chunks = Vec::new();
    let error = chat_completion_stream(&settings, &messages, 0.2, |delta| {
        chunks.push(delta.to_string());
    })
    .unwrap_err();
    assert_eq!(error, LlmError::Incomplete);
    assert_eq!(chunks, vec!["Partial"]);
    server.join().unwrap();
}

#[test]
fn chat_completion_stream_rejects_in_stream_errors() {
    let body = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"}}]}\n\n",
        "data: {\"error\":{\"message\":\"generation failed\"}}\n\n",
        "data: [DONE]\n\n"
    );
    let (settings, server) = mock_sse_server(body);
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    let mut chunks = Vec::new();
    let error = chat_completion_stream(&settings, &messages, 0.2, |delta| {
        chunks.push(delta.to_string());
    })
    .unwrap_err();
    assert_eq!(
        error,
        LlmError::Provider {
            detail: "generation failed".to_string(),
        }
    );
    assert_eq!(chunks, vec!["Partial"]);
    server.join().unwrap();
}

#[test]
fn chat_completion_stream_falls_back_to_plain_json() {
    let body = r#"{"choices":[{"message":{"content":"  Hello there.  "}}]}"#;
    let (settings, server) = mock_server(200, body);
    let messages = vec![serde_json::json!({"role":"user","content":"hi"})];
    let mut chunks = Vec::new();
    let answer = chat_completion_stream(&settings, &messages, 0.2, |delta| {
        chunks.push(delta.to_string());
    })
    .unwrap();
    assert_eq!(answer, "Hello there.");
    assert_eq!(chunks, vec!["Hello there."]);
    server.join().unwrap();
}
