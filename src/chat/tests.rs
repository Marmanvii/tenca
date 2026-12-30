use super::*;

use crate::config::SummaryConfig;
use crate::meeting::{Line, Note, Summary};
use std::io::{Read, Write};
use std::net::TcpListener;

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
        summary: Some(Summary {
            markdown: "### Decisions\n- Freeze hiring.".to_string(),
            model: None,
        }),
    }
}

fn mock_server(
    status: u16,
    body: &'static str,
    expected_body: Option<&'static str>,
) -> (SummaryConfig, std::thread::JoinHandle<()>) {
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
        if let Some(expected) = expected_body {
            let request = String::from_utf8_lossy(&buf);
            assert!(request.contains(expected), "{request}");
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

#[test]
fn context_includes_title_summary_notes_and_transcript_in_order() {
    let text = context(&sample());
    assert!(text.contains("Meeting: Budget review"));
    assert!(text.contains("Existing summary"));
    assert!(text.contains("### Decisions"));
    assert!(text.contains("- [00:30] check travel budget"));
    assert!(text.contains("[00:02] Them: We should freeze hiring."));
    assert!(text.contains("[01:05] You: I will update the sheet."));
    assert!(text.find("Meeting:").unwrap() < text.find("Existing summary").unwrap());
    assert!(text.find("Existing summary").unwrap() < text.find("User notes:").unwrap());
    assert!(text.find("User notes:").unwrap() < text.find("Transcript:").unwrap());
}

#[test]
fn context_omits_empty_sections() {
    let mut meeting = sample();
    meeting.summary = None;
    meeting.notes.clear();
    meeting.lines.clear();
    let text = context(&meeting);
    assert_eq!(text, "Meeting: Budget review");
    assert!(!text.contains("Existing summary"));
    assert!(!text.contains("User notes:"));
    assert!(!text.contains("Transcript:"));
}

#[test]
fn system_prompt_carries_grounding_rules_and_context() {
    let prompt = system_prompt(&sample());
    assert!(prompt.contains("[MM:SS]"));
    assert!(prompt.contains("Do not invent decisions, names, dates or action items."));
    assert!(prompt.contains("Answer in the language of the user's question."));
    assert!(prompt.contains("Meeting: Budget review"));
    assert!(prompt.contains("do not use em dashes"));
}

#[test]
fn build_messages_orders_system_recent_history_and_question() {
    let mut thread = ChatThread::default();
    for index in 0..14 {
        let role = if index % 2 == 0 {
            ChatRole::User
        } else {
            ChatRole::Assistant
        };
        thread.push(role, format!("m{index}"));
    }
    let messages = build_messages(&sample(), &thread.messages, "  What changed?  ");
    assert_eq!(messages.len(), 1 + HISTORY_LIMIT + 1);
    assert_eq!(messages[0]["role"].as_str(), Some("system"));
    assert_eq!(messages[1]["content"].as_str(), Some("m2"));
    assert_eq!(messages[12]["content"].as_str(), Some("m13"));
    assert_eq!(messages[13]["role"].as_str(), Some("user"));
    assert_eq!(messages[13]["content"].as_str(), Some("What changed?"));
}

#[test]
fn ask_posts_grounded_messages_and_returns_answer() {
    let body = r#"{"choices":[{"message":{"content":"Freeze hiring [00:02]."}}]}"#;
    let (settings, server) = mock_server(200, body, Some("Budget review"));
    let answer = ask(&settings, &sample(), &[], "What did we decide?").unwrap();
    assert_eq!(answer, "Freeze hiring [00:02].");
    server.join().unwrap();
}

#[test]
fn ask_preserves_llm_error_variants() {
    let (settings, server) = mock_server(500, r#"{"error":{"message":"Server down"}}"#, None);
    let error = ask(&settings, &sample(), &[], "What did we decide?").unwrap_err();
    assert_eq!(
        error,
        LlmError::Http {
            status: 500,
            detail: "Server down".to_string(),
        }
    );
    server.join().unwrap();

    let (settings, server) = mock_server(200, "not json", None);
    let error = ask(&settings, &sample(), &[], "What did we decide?").unwrap_err();
    assert_eq!(error, LlmError::InvalidJson);
    server.join().unwrap();

    let (settings, server) = mock_server(200, r#"{"choices":[{"message":{"content":""}}]}"#, None);
    let error = ask(&settings, &sample(), &[], "What did we decide?").unwrap_err();
    assert_eq!(error, LlmError::EmptyContent);
    server.join().unwrap();
}

#[test]
fn has_context_checks_all_meeting_sources() {
    let mut meeting = Meeting::default();
    assert!(!has_context(&meeting));
    meeting.title = "Only a title".to_string();
    assert!(!has_context(&meeting));
    meeting.notes.push(Note {
        at: 1.0,
        text: "note".to_string(),
    });
    assert!(has_context(&meeting));
    meeting.notes.clear();
    meeting.summary = Some(Summary {
        markdown: "summary".to_string(),
        model: None,
    });
    assert!(has_context(&meeting));
    meeting.summary = None;
    meeting.lines.push(Line {
        at: 1.0,
        channel: 0,
        speaker: None,
        text: "line".to_string(),
    });
    assert!(has_context(&meeting));
}

#[test]
fn preview_keeps_short_answers_and_truncates_long_ones_at_a_word_boundary() {
    assert_eq!(
        preview("Short answer [00:02].", PREVIEW_LIMIT),
        "Short answer [00:02]."
    );
    let long = "word ".repeat(80);
    let result = preview(&long, 60);
    assert!(result.chars().count() <= 60, "{result}");
    assert!(result.ends_with('…'), "{result}");
    assert!(!result.contains("  "), "{result}");
    assert!(
        result
            .trim_end_matches('…')
            .split(' ')
            .all(|part| part == "word"),
        "{result}"
    );
    assert_eq!(preview("abc", 0), "");
}

#[test]
fn preview_strips_markdown_but_keeps_timestamp_citations() {
    let result = preview(
        "## Decisions\n\n**Freeze hiring** and see [the plan](https://example.com) [00:24].",
        PREVIEW_LIMIT,
    );
    assert_eq!(result, "Decisions Freeze hiring and see the plan [00:24].");
}

#[test]
fn thread_helpers_trim_and_find_last_answer() {
    let mut thread = ChatThread::default();
    thread.push_pair("Question", "Answer");
    assert_eq!(thread.last_assistant_text(), Some("Answer"));
    assert_eq!(thread.trimmed_history().len(), 2);
    thread.clear();
    assert!(!thread.has_messages());
    assert_eq!(thread.last_assistant_text(), None);
}

#[test]
fn link_time_citations_marks_bracketed_timestamps_only() {
    assert_eq!(
        link_time_citations("Decided [00:24] and [1:02:03]."),
        "Decided [[00:24]](tenca-time:24) and [[1:02:03]](tenca-time:3723)."
    );
    assert_eq!(
        link_time_citations("See [00:24](https://example.com) and [00:24][ref]."),
        "See [00:24](https://example.com) and [00:24][ref]."
    );
    assert_eq!(link_time_citations("`[00:24]`"), "`[00:24]`");
    assert_eq!(
        link_time_citations("``[00:24]`` and ```[00:25]```"),
        "``[00:24]`` and ```[00:25]```"
    );
    assert_eq!(
        link_time_citations("```\n[00:24]\n```"),
        "```\n[00:24]\n```"
    );
    assert_eq!(
        link_time_citations("~~~\n[00:24]\n~~~"),
        "~~~\n[00:24]\n~~~"
    );
    assert_eq!(
        link_time_citations("````\n```\n[00:24]\n```\n````"),
        "````\n```\n[00:24]\n```\n````"
    );
    assert_eq!(
        link_time_citations("[details][00:24]\n[00:24]: https://example.com"),
        "[details][00:24]\n[00:24]: https://example.com"
    );
    assert_eq!(
        link_time_citations("At [00:24]: continue."),
        "At [[00:24]](tenca-time:24): continue."
    );
    assert_eq!(link_time_citations("[12:99] and [1]"), "[12:99] and [1]");
    assert_eq!(
        link_time_citations("[[00:24]](tenca-time:24)"),
        "[[00:24]](tenca-time:24)"
    );
    assert_eq!(
        link_time_citations("See [06:53][07:00][07:05][07:08] and [16:35][16:46]."),
        "See [[06:53]](tenca-time:413)[[07:00]](tenca-time:420)[[07:05]](tenca-time:425)[[07:08]](tenca-time:428) and [[16:35]](tenca-time:995)[[16:46]](tenca-time:1006)."
    );
    assert_eq!(
        link_time_citations("[details][00:24]"),
        "[details][00:24]"
    );
}

#[test]
fn parse_time_link_reads_seconds() {
    assert_eq!(parse_time_link("tenca-time:24"), Some(24.0));
    assert_eq!(parse_time_link("tenca-time://3723"), Some(3723.0));
    assert_eq!(parse_time_link("tenca-time:bad"), None);
    assert_eq!(parse_time_link("https://example.com"), None);
}
