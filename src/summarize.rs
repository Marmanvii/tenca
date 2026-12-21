//! End-of-meeting summaries through an OpenAI-compatible chat endpoint.

use crate::config::{SummaryConfig, SummaryPreset, DEFAULT_SUMMARY_PRESET};
use crate::errors;
use crate::meeting::{Meeting, Note};
use anyhow::{anyhow, Result};
use std::time::Duration;

const SYSTEM: &str = "You summarize meeting transcripts and notes. Reply with markdown only. \
Always include the user's notes in the summary, even when they add details the transcript does not mention. \
Use only facts present in the meeting, do not invent details, keep the language of the meeting, \
and do not use em dashes.";

const BUILTINS: [(&str, &str, &str); 4] = [
    (
        DEFAULT_SUMMARY_PRESET,
        "Standard",
        "Use short sections such as Overview, Decisions and Follow-ups when they fit the content. \
Write action items as Markdown task list items (`- [ ]`), with an owner or due date when the meeting states one.",
    ),
    (
        "brief",
        "Brief",
        "Keep it short: a two or three sentence overview followed by at most five key points. \
Skip minor details and use no more than two headings.",
    ),
    (
        "action-items",
        "Action items",
        "Focus on what happens next. List decisions and action items as Markdown task list items \
(`- [ ]`), each with an owner and due date when the meeting states one. \
Add a short overview only when the outcome needs context.",
    ),
    (
        "detailed",
        "Detailed",
        "Write a thorough summary with sections such as Context, Discussion, Decisions, \
Action items and Open questions when they fit the content. Capture important details, numbers \
and differing views, and write action items as Markdown task list items (`- [ ]`).",
    ),
];

/// Built-in presets followed by the custom presets saved in config.
pub fn presets(settings: &SummaryConfig) -> Vec<SummaryPreset> {
    let mut all = builtin_presets();
    all.extend(settings.presets.iter().cloned());
    all
}

pub fn builtin_presets() -> Vec<SummaryPreset> {
    BUILTINS
        .iter()
        .map(|(id, name, instructions)| SummaryPreset {
            id: (*id).to_string(),
            name: (*name).to_string(),
            instructions: (*instructions).to_string(),
        })
        .collect()
}

pub fn active_preset(settings: &SummaryConfig) -> SummaryPreset {
    let selected = settings.preset.trim();
    if let Some(preset) = builtin_presets().into_iter().find(|preset| preset.id == selected) {
        return preset;
    }
    if let Some(preset) = settings.presets.iter().find(|preset| preset.id == selected) {
        return preset.clone();
    }
    builtin_presets()
        .into_iter()
        .next()
        .expect("there is at least one built-in summary preset")
}

pub fn custom_preset_id(name: &str, existing: &[SummaryPreset]) -> String {
    let mut base = String::from("custom-");
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
        } else if !base.ends_with('-') {
            base.push('-');
        }
    }
    while base.ends_with('-') {
        base.pop();
    }
    if base == "custom" {
        base.push_str("-preset");
    }
    let mut id = base.clone();
    let mut suffix = 2;
    while builtin_presets().iter().any(|preset| preset.id == id)
        || existing.iter().any(|preset| preset.id == id)
    {
        id = format!("{base}-{suffix}");
        suffix += 1;
    }
    id
}

pub fn custom_preset(
    name: &str,
    instructions: &str,
    existing: &[SummaryPreset],
) -> Option<SummaryPreset> {
    let name = name.trim();
    let instructions = instructions.trim();
    if name.is_empty() || instructions.is_empty() {
        return None;
    }
    Some(SummaryPreset {
        id: custom_preset_id(name, existing),
        name: name.to_string(),
        instructions: instructions.to_string(),
    })
}

pub fn system_prompt(settings: &SummaryConfig) -> String {
    let preset = active_preset(settings);
    format!(
        "{SYSTEM}\n\nSummary preset: {}\n{}",
        preset.name.trim(),
        preset.instructions.trim()
    )
}

pub fn configured(settings: &SummaryConfig) -> bool {
    !settings.base_url.trim().is_empty() && !settings.model.trim().is_empty()
}

/// Short display name for a provider model id, e.g.
/// `openai/gpt-4o-mini` becomes `GPT-4o mini`.
pub fn model_label(model: &str) -> String {
    let id = model.trim().rsplit('/').next().unwrap_or("").trim();
    if id.is_empty() {
        return String::new();
    }
    let (base, tag) = match id.split_once(':') {
        Some((base, tag)) if !base.is_empty() && !tag.is_empty() => (base, Some(tag)),
        _ => (id, None),
    };
    let base = base.to_ascii_lowercase();
    let mut label = if let Some(rest) = base.strip_prefix("gpt-") {
        let words: Vec<String> = rest
            .split('-')
            .enumerate()
            .map(|(index, word)| {
                if index > 0 && matches!(word, "mini" | "nano" | "chat") {
                    word.to_string()
                } else {
                    title_word(word)
                }
            })
            .collect();
        format!("GPT-{}", words.join(" "))
    } else if base.starts_with("o1") || base.starts_with("o3") || base.starts_with("o4") {
        base.clone()
    } else {
        model_words(&base).join(" ")
    };
    if let Some(tag) = tag.filter(|tag| *tag != "latest") {
        label.push_str(&format!(" ({tag})"));
    }
    label
}

/// Label for the summary footer, keeping the stored value when the id has no
/// readable tail (for example `openai/`).
pub fn model_display(model: &str) -> String {
    let label = model_label(model);
    if label.is_empty() {
        model.trim().to_string()
    } else {
        label
    }
}

fn model_words(base: &str) -> Vec<String> {
    let mut words = Vec::new();
    for part in base.split(['-', '_']) {
        if part.is_empty() {
            continue;
        }
        // Keep a one-letter prefix with its digits (`r1` stays `R1`); split
        // longer names like `llama3.2` into `Llama 3.2`.
        let split = part
            .find(|ch: char| ch.is_ascii_digit())
            .filter(|index| *index > 1)
            .unwrap_or(part.len());
        if split < part.len() {
            words.push(title_word(&part[..split]));
            words.push(part[split..].to_string());
        } else {
            words.push(title_word(part));
        }
    }
    words
}

fn title_word(word: &str) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::new();
    out.extend(first.to_uppercase());
    out.push_str(chars.as_str());
    let brand = match out.as_str() {
        "Gpt" => Some("GPT"),
        "Ai" => Some("AI"),
        "Tts" => Some("TTS"),
        "Deepseek" => Some("DeepSeek"),
        "Openai" => Some("OpenAI"),
        _ => None,
    };
    if let Some(brand) = brand {
        return brand.to_string();
    }
    if let Some(digits) = out.strip_suffix('b') {
        if !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit()) {
            return format!("{digits}B");
        }
    }
    out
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
            { "role": "system", "content": system_prompt(settings) },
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

    let mut response = request.send(&payload).map_err(|_| {
        anyhow!(
            "The summary endpoint didn't answer. Check the endpoint URL and your internet connection."
        )
    })?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .read_to_string()
        .unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(anyhow!(
            "{}",
            errors::http_status_message("The summary endpoint", status, &error_detail(&text))
        ));
    }

    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| anyhow!("The summary endpoint returned a response Tenca couldn't read."))?;
    let content = json["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| {
            anyhow!("The summary endpoint returned a response without a summary. Check the model in Settings.")
        })?
        .trim()
        .to_string();
    if content.is_empty() {
        return Err(anyhow!(
            "The summary endpoint returned an empty summary. Try again."
        ));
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
            assert!(request.contains("Summary preset: Standard"), "{request}");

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
            ..SummaryConfig::default()
        };
        let summary = summarize(&settings, &sample()).unwrap();
        assert!(summary.contains("Freeze hiring"));
        server.join().unwrap();
    }

    #[test]
    fn built_in_presets_come_before_custom_ones() {
        let mut settings = SummaryConfig::default();
        settings.presets.push(SummaryPreset {
            id: "custom-client".to_string(),
            name: "Client brief".to_string(),
            instructions: "Keep it short.".to_string(),
        });
        let all = presets(&settings);
        assert_eq!(all[0].id, DEFAULT_SUMMARY_PRESET);
        assert_eq!(all[0].name, "Standard");
        assert_eq!(all.last().unwrap().id, "custom-client");
    }

    #[test]
    fn active_preset_falls_back_to_standard() {
        let mut settings = SummaryConfig::default();
        settings.preset = "missing".to_string();
        assert_eq!(active_preset(&settings).id, DEFAULT_SUMMARY_PRESET);
        settings.preset = "brief".to_string();
        assert_eq!(active_preset(&settings).name, "Brief");
    }

    #[test]
    fn system_prompt_carries_the_selected_preset() {
        let mut settings = SummaryConfig::default();
        let preset = custom_preset("Client brief", "Keep it under 150 words.", &[]).unwrap();
        assert_eq!(preset.id, "custom-client-brief");
        settings.preset = preset.id.clone();
        settings.presets.push(preset);
        let prompt = system_prompt(&settings);
        assert!(prompt.contains("Summary preset: Client brief"));
        assert!(prompt.contains("Keep it under 150 words."));
        assert!(prompt.contains("do not use em dashes"));
    }

    #[test]
    fn custom_preset_names_need_unique_ids_and_content() {
        let first = custom_preset("Weekly sync", "Only decisions.", &[]).unwrap();
        let second = custom_preset("Weekly sync", "Only risks.", &[first.clone()]).unwrap();
        assert_eq!(first.id, "custom-weekly-sync");
        assert_eq!(second.id, "custom-weekly-sync-2");
        assert!(custom_preset("   ", "Rules", &[]).is_none());
        assert!(custom_preset("Name", "   ", &[]).is_none());
        assert_eq!(custom_preset_id("???", &[]), "custom-preset");
    }

    #[test]
    fn model_labels_are_friendly_and_keep_brands() {
        assert_eq!(model_label("openai/gpt-4o-mini"), "GPT-4o mini");
        assert_eq!(model_label("openai/gpt-4.1-mini"), "GPT-4.1 mini");
        assert_eq!(model_label("openai/gpt-4-turbo"), "GPT-4 Turbo");
        assert_eq!(model_label("openai/gpt-4o-mini-tts"), "GPT-4o mini TTS");
        assert_eq!(model_label("openai/o3-mini"), "o3-mini");
        assert_eq!(model_label("anthropic/claude-3.5-sonnet"), "Claude 3.5 Sonnet");
        assert_eq!(model_label("google/gemini-2.0-flash"), "Gemini 2.0 Flash");
        assert_eq!(model_label("deepseek/deepseek-chat"), "DeepSeek Chat");
        assert_eq!(
            model_label("meta-llama/llama-3.1-70b-instruct"),
            "Llama 3.1 70B Instruct"
        );
        assert_eq!(model_label("deepseek/deepseek-r1"), "DeepSeek R1");
        assert_eq!(
            model_label("qwen/qwen2.5-72b-instruct"),
            "Qwen 2.5 72B Instruct"
        );
    }

    #[test]
    fn model_display_keeps_unreadable_ids() {
        assert_eq!(model_display("openai/"), "openai/");
        assert_eq!(model_display("openai/gpt-4o-mini"), "GPT-4o mini");
        assert_eq!(model_display("  "), "");
    }

    #[test]
    fn model_labels_handle_local_tags_and_blanks() {
        assert_eq!(model_label("llama3.2:8b"), "Llama 3.2 (8b)");
        assert_eq!(model_label("llama3.2:latest"), "Llama 3.2");
        assert_eq!(model_label("gpt-4o"), "GPT-4o");
        assert_eq!(model_label("  "), "");
    }
}
