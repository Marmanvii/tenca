//! End-of-meeting summaries through an OpenAI-compatible chat endpoint.

use crate::config::{Language, SummaryConfig, SummaryPreset, DEFAULT_SUMMARY_PRESET};
use crate::errors;
use crate::meeting::{Meeting, Note};
use anyhow::{anyhow, Result};
use std::time::Duration;
use whatlang::Lang;

mod request;
#[cfg(test)]
mod tests;

pub use request::*;

const SYSTEM: &str = "You summarize meeting transcripts and notes. Reply with markdown only. \
Always include the user's notes in the summary, even when they add details the transcript does not mention. \
Use only facts present in the meeting, do not invent details, and do not use em dashes.";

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

fn builtin_text(id: &str) -> Option<(&'static str, &'static str)> {
    BUILTINS
        .iter()
        .find(|(builtin, _, _)| *builtin == id)
        .map(|(_, name, instructions)| (*name, *instructions))
}

pub fn preset_display_name(preset: &SummaryPreset) -> String {
    builtin_text(&preset.id)
        .map(|(name, _)| crate::i18n::t(name))
        .unwrap_or_else(|| preset.name.clone())
}

/// Name used in menus and accessibility labels, marking custom presets so a
/// localized built-in cannot hide them.
pub fn preset_choice_name(preset: &SummaryPreset) -> String {
    let name = preset_display_name(preset);
    if builtin_text(&preset.id).is_some() {
        name
    } else {
        crate::i18n::t_args("{name} (custom)", &[("name", name)])
    }
}

pub fn preset_display_instructions(preset: &SummaryPreset) -> String {
    builtin_text(&preset.id)
        .map(|(_, instructions)| crate::i18n::t(instructions))
        .unwrap_or_else(|| preset.instructions.clone())
}

fn lang_from_code(code: &str) -> Option<Lang> {
    let code = code.trim();
    if code.is_empty() {
        return None;
    }
    let lower = code.to_ascii_lowercase();
    if let Some(language) = Lang::from_code(lower.clone()) {
        return Some(language);
    }
    match lower.as_str() {
        "en" => Some(Lang::Eng),
        "es" => Some(Lang::Spa),
        _ => None,
    }
}

fn explicit_summary_language(meeting: &Meeting) -> Option<Lang> {
    match meeting
        .summary_language
        .as_deref()
        .and_then(Language::from_code)?
    {
        Language::English => Some(Lang::Eng),
        Language::Spanish => Some(Lang::Spa),
    }
}

/// Language of the meeting, from the front matter or detected from the transcript.
pub fn meeting_language(meeting: &Meeting) -> Option<Lang> {
    if let Some(language) = meeting.language.as_deref().and_then(lang_from_code) {
        return Some(language);
    }
    let mut text = String::new();
    for line in &meeting.lines {
        text.push_str(&line.text);
        text.push(' ');
    }
    if text.trim().is_empty() {
        for note in &meeting.notes {
            text.push_str(&note.text);
            text.push(' ');
        }
    }
    crate::language::detect(&text)
}

/// Target language for the summary: the explicit choice, otherwise the meeting language.
pub fn summary_language(meeting: &Meeting) -> Option<Lang> {
    explicit_summary_language(meeting).or_else(|| meeting_language(meeting))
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
    if let Some(preset) = builtin_presets()
        .into_iter()
        .find(|preset| preset.id == selected)
    {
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

fn language_instruction(meeting: &Meeting) -> String {
    if let Some(target) = explicit_summary_language(meeting) {
        return format!("Write the summary in {}.", target.eng_name());
    }
    match meeting_language(meeting) {
        Some(language) => format!(
            "Write the summary in {}, the language of the meeting.",
            language.eng_name()
        ),
        None => "Write the summary in the same language as the meeting.".to_string(),
    }
}

fn prompt_preset(settings: &SummaryConfig, target: Option<Lang>) -> (String, String) {
    let preset = active_preset(settings);
    if let Some((name, instructions)) = builtin_text(&preset.id) {
        let language = match target {
            Some(Lang::Spa) => Language::Spanish,
            _ => Language::English,
        };
        (
            crate::i18n::t_for(language, name),
            crate::i18n::t_for(language, instructions),
        )
    } else {
        (preset.name, preset.instructions)
    }
}

pub fn system_prompt(settings: &SummaryConfig, meeting: &Meeting) -> String {
    let target = summary_language(meeting);
    let (name, instructions) = prompt_preset(settings, target);
    format!(
        "{SYSTEM}\n\n{}\nSummary preset: {}\n{}",
        language_instruction(meeting),
        name.trim(),
        instructions.trim()
    )
}

pub fn configured(settings: &SummaryConfig) -> bool {
    !settings.base_url.trim().is_empty() && !settings.model.trim().is_empty()
}
