//! End-of-meeting summaries through an OpenAI-compatible chat endpoint.

use crate::config::SummaryConfig;
use crate::meeting::{Meeting, Note};
use anyhow::{anyhow, Context, Result};
use std::time::Duration;

const SYSTEM: &str = "You summarize meeting transcripts and notes. Reply with markdown only. \
Use short sections such as Overview, Decisions and Follow-ups when they fit the content. \
Always include the user's notes in the summary, even when they add details the transcript does not mention. \
Use only facts present in the meeting, do not invent details, keep the language of the meeting, \
and do not use em dashes.";

pub fn configured(settings: &SummaryConfig) -> bool {
    !settings.base_url.trim().is_empty() && !settings.model.trim().is_empty()
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

pub fn has_content(meeting: &Meeting) -> bool {
    !meeting.lines.is_empty() || !meeting.notes.is_empty()
}

pub fn user_prompt(meeting: &Meeting) -> String {
    let mut text = String::new();
    if !meeting.title.trim().is_empty() {
        text.push_str("Meeting: ");
        text.push_str(meeting.title.trim());
        text.push('\n');
    }
    if !meeting.lines.is_empty() {
        text.push_str("\nTranscript:\n");
        for line in &meeting.lines {
            let who = crate::meeting::speaker_name(line.channel, line.speaker);
            text.push_str(&format!(
                "[{}] {who}: {}\n",
                clock(line.at),
                line.text.trim()
            ));
        }
    }
    if !meeting.notes.is_empty() {
        text.push_str("\nUser notes (include these in the summary, even if the transcript does not mention them):\n");
        for Note { at, text: body } in &meeting.notes {
            text.push_str(&format!("- [{}] {}\n", clock(*at), body.trim()));
        }
    }
    text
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
        return "empty response".to_string();
    }
    trimmed.chars().take(300).collect()
}

fn endpoint(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    }
}

pub fn summarize(settings: &SummaryConfig, meeting: &Meeting) -> Result<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .into();

    let body = serde_json::json!({
        "model": settings.model.trim(),
        "temperature": 0.2,
        "messages": [
            { "role": "system", "content": SYSTEM },
            { "role": "user", "content": user_prompt(meeting) },
        ],
    });
    let payload = serde_json::to_vec(&body)?;

    let key = settings.api_key.trim();
    let mut request = agent
        .post(&endpoint(&settings.base_url))
        .header("Content-Type", "application/json")
        .header("X-Title", "Tenca");
    if !key.is_empty() {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }

    let mut response = request
        .send(&payload)
        .context("summary endpoint did not answer")?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(anyhow!(
            "summary endpoint returned HTTP {status}: {}",
            error_detail(&text)
        ));
    }

    let json: serde_json::Value =
        serde_json::from_str(&text).context("summary response is not JSON")?;
    let content = json["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| anyhow!("summary response has no message content"))?
        .trim()
        .to_string();
    if content.is_empty() {
        return Err(anyhow!("summary endpoint returned an empty summary"));
    }
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::Line;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn sample() -> Meeting {
        Meeting {
            title: "Budget review".to_string(),
            started: "2026-12-10 15:50".to_string(),
            duration: None,
            lines: vec![
                Line {
                    at: 2.0,
                    channel: 1,
                speaker: None,
                    text: "We should freeze hiring.".to_string(),
                },
                Line {
                    at: 65.0,
                    channel: 0,
                speaker: None,
                    text: "I will update the sheet.".to_string(),
                },
            ],
            notes: vec![Note {
                at: 30.0,
                text: "check travel budget".to_string(),
            }],
            summary: None,
        }
    }

    #[test]
    fn prompt_carries_title_notes_and_speakers() {
        let prompt = user_prompt(&sample());
        assert!(prompt.contains("Meeting: Budget review"));
        assert!(prompt.contains("- [00:30] check travel budget"));
        assert!(prompt.contains("[00:02] Them: We should freeze hiring."));
        assert!(prompt.contains("[01:05] You: I will update the sheet."));
        assert!(prompt.contains("User notes (include these in the summary"));
        assert!(prompt.find("Transcript:").unwrap() < prompt.find("User notes").unwrap());
    }

    #[test]
    fn prompt_labels_diarized_remote_speakers() {
        let mut meeting = sample();
        meeting.lines.push(Line {
            at: 120.0,
            channel: 1,
            speaker: Some(2),
            text: "Second remote speaker.".to_string(),
        });
        let prompt = user_prompt(&meeting);
        assert!(prompt.contains("[02:00] Them 2: Second remote speaker."), "{prompt}");
    }

    #[test]
    fn notes_alone_count_as_summarizable_content() {
        let mut meeting = sample();
        meeting.lines.clear();
        assert!(has_content(&meeting));
        let prompt = user_prompt(&meeting);
        assert!(prompt.contains("- [00:30] check travel budget"));
        assert!(!prompt.contains("Transcript:"));
        meeting.notes.clear();
        assert!(!has_content(&meeting));
    }

    #[test]
    fn reads_the_first_error_message() {
        let detail = error_detail(r#"{"error":{"message":"Invalid API key"}}"#);
        assert_eq!(detail, "Invalid API key");
        assert_eq!(error_detail("plain failure"), "plain failure");
    }

    #[test]
    fn posts_to_chat_completions_and_returns_content() {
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
            assert!(headers.starts_with("post /v1/chat/completions "), "{headers}");
            assert!(headers.contains("authorization: bearer test-key"), "{headers}");
            assert!(request.contains("\"model\":\"test/model\""), "{request}");

            let body = serde_json::json!({
                "choices": [{ "message": { "content": "### Decisions\n- Freeze hiring." } }]
            })
            .to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        });

        let settings = SummaryConfig {
            base_url: format!("http://{addr}/v1"),
            model: "test/model".to_string(),
            api_key: "test-key".to_string(),
            auto: false,
        };
        let summary = summarize(&settings, &sample()).unwrap();
        assert!(summary.contains("Freeze hiring"));
        server.join().unwrap();
    }
}
