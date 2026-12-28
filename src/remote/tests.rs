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

fn mock_server(
    status: u16,
    body: &'static str,
) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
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
    let remote = RemoteConfig {
        provider: RemoteProvider::Deepgram,
        ..remote
    };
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
    assert!(
        headers_lower.starts_with("post /v1/audio/transcriptions "),
        "{headers}"
    );
    assert!(
        headers_lower.contains("authorization: bearer sk-test"),
        "{headers}"
    );
    let body = String::from_utf8_lossy(&body);
    assert!(
        body.contains("name=\"model\"\r\n\r\ngpt-4o-mini-transcribe"),
        "{body}"
    );
    assert!(body.contains("name=\"language\"\r\n\r\nes"), "{body}");
    assert!(
        body.contains("name=\"file\"; filename=\"clip.wav\""),
        "{body}"
    );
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
    assert!(
        headers_lower.starts_with("post /v1/listen?model=nova-3&language=es "),
        "{headers}"
    );
    assert!(
        headers_lower.contains("authorization: token dg-key"),
        "{headers}"
    );
    assert!(
        headers_lower.contains("content-type: audio/wav"),
        "{headers}"
    );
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
    assert!(
        headers_lower.starts_with("post /v1/audio/transcriptions "),
        "{headers}"
    );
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
    assert!(
        headers_lower.contains("authorization: token dg-key"),
        "{headers}"
    );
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
        headers
            .to_lowercase()
            .starts_with("post /v1/listen?model=nova-3&language=en&diarize=true "),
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
        models_url(
            "https://api.deepgram.com/v1/listen",
            RemoteProvider::Deepgram
        ),
        "https://api.deepgram.com/v1/models"
    );
}
