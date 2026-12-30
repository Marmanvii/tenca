//! Grounded questions about one meeting, over the shared chat-completions client.

pub mod store;

use crate::config::SummaryConfig;
use crate::llm::{chat_completion, chat_completion_stream, LlmError};
use crate::meeting::Meeting;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Number of previous messages sent to the model (six exchanges).
pub const HISTORY_LIMIT: usize = 12;

/// Character budget for the compact answer preview in the bar.
pub const PREVIEW_LIMIT: usize = 220;

const RULES: &str = "You answer questions about one meeting. Use only facts from the meeting record below. \
Cite transcript moments with [MM:SS] when you use them. Do not invent decisions, names, dates or action items. \
If the record does not answer the question, say so plainly. Answer in the language of the user's question. \
Reply in Markdown only, and do not use em dashes.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    User,
    Assistant,
}

impl ChatRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatThread {
    pub messages: Vec<ChatMessage>,
}

impl ChatThread {
    pub fn push(&mut self, role: ChatRole, content: impl Into<String>) {
        self.messages.push(ChatMessage::new(role, content));
    }

    pub fn push_user(&mut self, content: impl Into<String>) {
        self.push(ChatRole::User, content);
    }

    pub fn push_assistant(&mut self, content: impl Into<String>) {
        self.push(ChatRole::Assistant, content);
    }

    /// Save one completed exchange; pending and failed questions stay in memory.
    pub fn push_pair(&mut self, question: &str, answer: &str) {
        self.push_user(question);
        self.push_assistant(answer);
    }

    /// Most recent messages, oldest first, bounded to the request history window.
    pub fn trimmed_history(&self) -> &[ChatMessage] {
        let start = self.messages.len().saturating_sub(HISTORY_LIMIT);
        &self.messages[start..]
    }

    pub fn last_assistant(&self) -> Option<&ChatMessage> {
        self.messages
            .iter()
            .rev()
            .find(|message| message.role == ChatRole::Assistant)
    }

    pub fn last_assistant_text(&self) -> Option<&str> {
        self.last_assistant()
            .map(|message| message.content.as_str())
    }

    pub fn has_messages(&self) -> bool {
        !self.messages.is_empty()
    }

    pub fn clear(&mut self) {
        self.messages.clear();
    }
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// Title, summary, notes and transcript, in that order, omitting empty sections.
pub fn context(meeting: &Meeting) -> String {
    let mut text = String::new();
    if !meeting.title.trim().is_empty() {
        text.push_str("Meeting: ");
        text.push_str(meeting.title.trim());
        text.push('\n');
    }
    if let Some(summary) = meeting
        .summary
        .as_ref()
        .filter(|summary| !summary.markdown.trim().is_empty())
    {
        text.push_str(
            "\nExisting summary (already written from this meeting, not a transcript quote):\n",
        );
        text.push_str(summary.markdown.trim());
        text.push('\n');
    }
    if !meeting.notes.is_empty() {
        text.push_str("\nUser notes:\n");
        for note in &meeting.notes {
            text.push_str(&format!("- [{}] {}\n", clock(note.at), note.text.trim()));
        }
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
    text.trim_end().to_string()
}

pub fn system_prompt(meeting: &Meeting) -> String {
    format!("{RULES}\n\n{}", context(meeting))
}

pub fn build_messages(meeting: &Meeting, history: &[ChatMessage], question: &str) -> Vec<Value> {
    let recent = history
        .get(history.len().saturating_sub(HISTORY_LIMIT)..)
        .unwrap_or(&[]);
    let mut messages = Vec::with_capacity(recent.len() + 2);
    messages.push(json!({
        "role": "system",
        "content": system_prompt(meeting),
    }));
    for message in recent {
        messages.push(json!({
            "role": message.role.as_str(),
            "content": message.content,
        }));
    }
    messages.push(json!({
        "role": "user",
        "content": question.trim(),
    }));
    messages
}

pub fn ask(
    settings: &SummaryConfig,
    meeting: &Meeting,
    history: &[ChatMessage],
    question: &str,
) -> Result<String, LlmError> {
    let messages = build_messages(meeting, history, question);
    chat_completion(settings, &messages, 0.2)
}

pub fn ask_stream<F>(
    settings: &SummaryConfig,
    meeting: &Meeting,
    history: &[ChatMessage],
    question: &str,
    on_delta: F,
) -> Result<String, LlmError>
where
    F: FnMut(&str),
{
    let messages = build_messages(meeting, history, question);
    chat_completion_stream(settings, &messages, 0.2, on_delta)
}

pub fn has_context(meeting: &Meeting) -> bool {
    !meeting.lines.is_empty()
        || !meeting.notes.is_empty()
        || meeting
            .summary
            .as_ref()
            .is_some_and(|summary| !summary.markdown.trim().is_empty())
}

fn strip_ordered_list_prefix(text: &str) -> Option<&str> {
    let digits = text
        .char_indices()
        .take_while(|(_, ch)| ch.is_ascii_digit())
        .count();
    if digits == 0 {
        return None;
    }
    let rest = text.get(digits..)?;
    let rest = rest
        .strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))?;
    Some(rest)
}

fn strip_inline_markdown(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '[' {
            if let Some(close_offset) = chars[i + 1..].iter().position(|ch| *ch == ']') {
                let close = i + 1 + close_offset;
                if chars.get(close + 1) == Some(&'(') {
                    if let Some(paren_offset) = chars[close + 2..].iter().position(|ch| *ch == ')')
                    {
                        for ch in &chars[i + 1..close] {
                            out.push(*ch);
                        }
                        i = close + 3 + paren_offset;
                        continue;
                    }
                }
            }
        }
        match chars[i] {
            '*' | '_' | '`' => {
                i += 1;
            }
            ch => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

pub fn plain_text(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let mut current = line.trim();
        if current.is_empty() {
            continue;
        }
        loop {
            if let Some(rest) = current.strip_prefix('#') {
                current = rest.trim_start_matches('#').trim_start();
                continue;
            }
            if let Some(rest) = current.strip_prefix('>') {
                current = rest.trim_start();
                continue;
            }
            if let Some(rest) = current
                .strip_prefix("- ")
                .or_else(|| current.strip_prefix("* "))
                .or_else(|| current.strip_prefix("+ "))
            {
                current = rest.trim_start();
                continue;
            }
            if let Some(rest) = strip_ordered_list_prefix(current) {
                current = rest.trim_start();
                continue;
            }
            break;
        }
        let plain = strip_inline_markdown(current);
        if !plain.trim().is_empty() {
            lines.push(plain);
        }
    }
    lines
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Prefix used by Markdown links that represent transcript timestamps.
pub const TIME_LINK_PREFIX: &str = "tenca-time:";

fn parse_clock_label(label: &str) -> Option<u64> {
    let parts: Vec<&str> = label.split(':').collect();
    if parts.len() != 2 && parts.len() != 3 {
        return None;
    }
    if parts.iter().any(|part| {
        part.is_empty()
            || part.len() > 3
            || !part.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        return None;
    }
    let values: Vec<u64> = parts
        .iter()
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    match values.as_slice() {
        [minutes, seconds] if *seconds < 60 => Some(minutes * 60 + seconds),
        [hours, minutes, seconds] if *minutes < 60 && *seconds < 60 => {
            Some(hours * 3600 + minutes * 60 + seconds)
        }
        _ => None,
    }
}

fn parse_citation_at(text: &str, start: usize) -> Option<(&str, u64, usize)> {
    let rest = text.get(start + 1..)?;
    let close = rest.find(']')?;
    let label = &rest[..close];
    if label.is_empty() || label.len() > 12 {
        return None;
    }
    let seconds = parse_clock_label(label)?;
    Some((label, seconds, start + 1 + close + 1))
}

fn fence_run_at_line_start(text: &str, line_start: usize) -> Option<(usize, u8, usize)> {
    let rest = &text[line_start..];
    let bytes = rest.as_bytes();
    let mut offset = 0;
    while offset < bytes.len() && offset < 3 && bytes[offset] == b' ' {
        offset += 1;
    }
    let fence_byte = *bytes.get(offset)?;
    if fence_byte != b'`' && fence_byte != b'~' {
        return None;
    }
    let run_len = bytes[offset..]
        .iter()
        .take_while(|byte| **byte == fence_byte)
        .count();
    if run_len < 3 {
        return None;
    }
    Some((offset, fence_byte, run_len))
}

fn line_rest_is_blank(text: &str, from: usize) -> bool {
    text[from..]
        .chars()
        .take_while(|ch| *ch != '\n')
        .all(|ch| matches!(ch, ' ' | '\t' | '\r'))
}

fn line_prefix_is_blank(text: &str, index: usize) -> bool {
    let start = text[..index].rfind('\n').map_or(0, |line| line + 1);
    text[start..index]
        .chars()
        .all(|ch| matches!(ch, ' ' | '\t'))
}

fn is_reference_link(text: &str, start: usize, end: usize) -> bool {
    let previous = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    if matches!(previous, Some('[' | '!' | ']')) || matches!(after, Some('(' | ']')) {
        return true;
    }
    if after == Some('[') {
        return parse_citation_at(text, end).is_none();
    }
    after == Some(':') && line_prefix_is_blank(text, start)
}

/// Turn bracketed transcript timestamps in an answer into internal Markdown
/// links without touching existing links or code spans.
pub fn link_time_citations(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut line_start = true;
    let mut fence: Option<(u8, usize)> = None;
    let mut inline_code: Option<usize> = None;
    let mut last_citation_end: Option<usize> = None;
    while index < bytes.len() {
        if let Some((fence_byte, fence_len)) = fence {
            if line_start {
                if let Some((indent, run_byte, run_len)) = fence_run_at_line_start(text, index) {
                    if run_byte == fence_byte && run_len >= fence_len {
                        let run_end = index + indent + run_len;
                        if line_rest_is_blank(text, run_end) {
                            out.push_str(&text[index..run_end]);
                            index = run_end;
                            fence = None;
                            line_start = false;
                            continue;
                        }
                    }
                }
            }
            let ch = text[index..].chars().next().unwrap_or('\0');
            out.push(ch);
            index += ch.len_utf8();
            line_start = ch == '\n';
            continue;
        }

        if line_start && inline_code.is_none() {
            if let Some((indent, run_byte, run_len)) = fence_run_at_line_start(text, index) {
                let run_end = index + indent + run_len;
                out.push_str(&text[index..run_end]);
                index = run_end;
                fence = Some((run_byte, run_len));
                line_start = false;
                continue;
            }
        }

        if bytes[index] == b'`' {
            let run_len = bytes[index..]
                .iter()
                .take_while(|byte| **byte == b'`')
                .count();
            let run_end = index + run_len;
            out.push_str(&text[index..run_end]);
            match inline_code {
                Some(open_len) if open_len == run_len => inline_code = None,
                None => inline_code = Some(run_len),
                _ => {}
            }
            index = run_end;
            line_start = false;
            continue;
        }

        if inline_code.is_none()
            && bytes[index] == b'['
            && !(index > 0 && bytes[index - 1] == b'[')
        {
            if let Some((label, seconds, end)) = parse_citation_at(text, index) {
                let adjacent = last_citation_end == Some(index);
                if adjacent || !is_reference_link(text, index, end) {
                    out.push('[');
                    out.push('[');
                    out.push_str(label);
                    out.push(']');
                    out.push(']');
                    out.push('(');
                    out.push_str(TIME_LINK_PREFIX);
                    out.push_str(&seconds.to_string());
                    out.push(')');
                    last_citation_end = Some(end);
                    index = end;
                    continue;
                }
            }
        }
        let ch = text[index..].chars().next().unwrap_or('\0');
        out.push(ch);
        index += ch.len_utf8();
        line_start = ch == '\n';
    }
    out
}

pub fn parse_time_link(url: &str) -> Option<f64> {
    let rest = url.strip_prefix(TIME_LINK_PREFIX)?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    rest.parse::<u64>().ok().map(|seconds| seconds as f64)
}

/// Plain-text preview for the bar, bounded at a word boundary with an ellipsis.
pub fn preview(text: &str, max_chars: usize) -> String {
    let plain = plain_text(text);
    let trimmed = plain.trim();
    if max_chars == 0 {
        return String::new();
    }
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let budget = max_chars.saturating_sub(1);
    if budget == 0 {
        return "…".to_string();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let mut cut = budget.min(chars.len());
    if cut < chars.len() && !chars[cut].is_whitespace() {
        if let Some(space) = chars[..cut].iter().rposition(|ch| ch.is_whitespace()) {
            if space > 0 {
                cut = space;
            }
        }
    }
    let prefix: String = chars[..cut].iter().collect();
    let prefix =
        prefix.trim_end_matches(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';' | ':'));
    format!("{prefix}…")
}

#[cfg(test)]
mod tests;
