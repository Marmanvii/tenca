use super::*;
use crate::llm::{chat_completion, LlmError};
use crate::tr;
#[cfg(test)]
pub(super) use crate::llm::error_detail;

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

pub(super) fn model_words(base: &str) -> Vec<String> {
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

pub(super) fn title_word(word: &str) -> String {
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

pub(super) fn clock(seconds: f64) -> String {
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

fn summary_error(err: LlmError) -> anyhow::Error {
    match err {
        LlmError::Transport => anyhow!(
            "{}",
            tr!("The summary endpoint didn't answer. Check the endpoint URL and your internet connection.")
        ),
        LlmError::Http { status, detail } => anyhow!(
            "{}",
            errors::http_status_message(&tr!("The summary endpoint"), status, &detail)
        ),
        LlmError::InvalidJson => anyhow!(
            "{}",
            tr!("The summary endpoint returned a response Tenca couldn't read.")
        ),
        LlmError::MissingContent => anyhow!(
            "{}",
            tr!("The summary endpoint returned a response without a summary. Check the model in Settings.")
        ),
        LlmError::EmptyContent => anyhow!(
            "{}",
            tr!("The summary endpoint returned an empty summary. Try again.")
        ),
        LlmError::Incomplete | LlmError::Provider { .. } => anyhow!(
            "{}",
            tr!("The summary endpoint returned a response Tenca couldn't read.")
        ),
    }
}

pub fn summarize(settings: &SummaryConfig, meeting: &Meeting) -> Result<String> {
    let messages = vec![
        serde_json::json!({
            "role": "system",
            "content": system_prompt(settings, meeting),
        }),
        serde_json::json!({
            "role": "user",
            "content": user_prompt(meeting),
        }),
    ];
    chat_completion(settings, &messages, 0.2).map_err(summary_error)
}
