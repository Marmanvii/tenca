//! End-of-meeting summaries through an OpenAI-compatible chat endpoint.

use crate::config::{SummaryConfig, SummaryPreset, DEFAULT_SUMMARY_PRESET};
use crate::errors;
use crate::tr;
use crate::meeting::{Meeting, Note};
use anyhow::{anyhow, Result};
use std::time::Duration;


mod request;
#[cfg(test)]
mod tests;

pub use request::*;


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

pub fn preset_display_name(preset: &SummaryPreset) -> String {
    match preset.id.as_str() {
        DEFAULT_SUMMARY_PRESET => tr!("Standard"),
        "brief" => tr!("Brief"),
        "action-items" => tr!("Action items"),
        "detailed" => tr!("Detailed"),
        _ => preset.name.clone(),
    }
}

pub fn preset_display_instructions(preset: &SummaryPreset) -> String {
    match preset.id.as_str() {
        DEFAULT_SUMMARY_PRESET => tr!("Use short sections such as Overview, Decisions and Follow-ups when they fit the content. Write action items as Markdown task list items (`- [ ]`), with an owner or due date when the meeting states one."),
        "brief" => tr!("Keep it short: a two or three sentence overview followed by at most five key points. Skip minor details and use no more than two headings."),
        "action-items" => tr!("Focus on what happens next. List decisions and action items as Markdown task list items (`- [ ]`), each with an owner and due date when the meeting states one. Add a short overview only when the outcome needs context."),
        "detailed" => tr!("Write a thorough summary with sections such as Context, Discussion, Decisions, Action items and Open questions when they fit the content. Capture important details, numbers and differing views, and write action items as Markdown task list items (`- [ ]`)."),
        _ => preset.instructions.clone(),
    }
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
