use super::request::*;
use super::*;

use crate::meeting::Line;
use std::io::{Read, Write};
use std::net::TcpListener;
use whatlang::Lang;

fn sample() -> Meeting {
    Meeting {
        title: "Budget review".to_string(),
        started: "2026-12-10 15:50".to_string(),
        duration: None,
        language: None,
        summary_language: None,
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
    assert!(
        prompt.contains("[02:00] Them 2: Second remote speaker."),
        "{prompt}"
    );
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
        assert!(
            headers.starts_with("post /v1/chat/completions "),
            "{headers}"
        );
        assert!(
            headers.contains("authorization: bearer test-key"),
            "{headers}"
        );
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
    let prompt = system_prompt(&settings, &sample());
    assert!(prompt.contains("Summary preset: Client brief"));
    assert!(prompt.contains("Keep it under 150 words."));
    assert!(prompt.contains("do not use em dashes"));
}

#[test]
fn spanish_meeting_uses_spanish_prompt_and_preset() {
    let mut meeting = sample();
    meeting.lines = vec![
        Line {
            at: 1.0,
            channel: 1,
            speaker: None,
            text: "Tenemos que revisar el presupuesto y las notas de la reunión antes del viernes."
                .to_string(),
        },
        Line {
            at: 5.0,
            channel: 0,
            speaker: None,
            text: "Sí, voy a compartir el resumen con el equipo.".to_string(),
        },
    ];
    let settings = SummaryConfig::default();
    assert_eq!(meeting_language(&meeting), Some(Lang::Spa));
    let prompt = system_prompt(&settings, &meeting);
    assert!(
        prompt.contains("Write the summary in Spanish, the language of the meeting."),
        "{prompt}"
    );
    assert!(prompt.contains("Summary preset: Estándar"), "{prompt}");
    assert!(prompt.contains("Usa secciones breves"), "{prompt}");
}

#[test]
fn explicit_summary_language_overrides_the_meeting_language() {
    let mut meeting = sample();
    meeting.lines = vec![Line {
        at: 1.0,
        channel: 1,
        speaker: None,
        text: "Tenemos que revisar el presupuesto y las notas de la reunión antes del viernes."
            .to_string(),
    }];
    meeting.summary_language = Some("en".to_string());
    let settings = SummaryConfig::default();
    let prompt = system_prompt(&settings, &meeting);
    assert!(prompt.contains("Write the summary in English."), "{prompt}");
    assert!(prompt.contains("Summary preset: Standard"), "{prompt}");
    assert!(prompt.contains("Use short sections"), "{prompt}");
}

#[test]
fn stored_meeting_language_skips_detection() {
    let mut meeting = sample();
    meeting.language = Some("es".to_string());
    assert_eq!(meeting_language(&meeting), Some(Lang::Spa));
    assert_eq!(summary_language(&meeting), Some(Lang::Spa));
    meeting.summary_language = Some("en".to_string());
    assert_eq!(summary_language(&meeting), Some(Lang::Eng));
}

#[test]
fn detected_language_other_than_english_or_spanish_drives_the_prompt() {
    let mut meeting = sample();
    meeting.lines = vec![Line {
        at: 1.0,
        channel: 1,
        speaker: None,
        text: "Precisamos revisar o orçamento e as notas da reunião antes de sexta-feira."
            .to_string(),
    }];
    let settings = SummaryConfig::default();
    assert_eq!(meeting_language(&meeting), Some(Lang::Por));
    let prompt = system_prompt(&settings, &meeting);
    assert!(
        prompt.contains("Write the summary in Portuguese, the language of the meeting."),
        "{prompt}"
    );
    assert!(prompt.contains("Summary preset: Standard"), "{prompt}");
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
    assert_eq!(
        model_label("anthropic/claude-3.5-sonnet"),
        "Claude 3.5 Sonnet"
    );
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
