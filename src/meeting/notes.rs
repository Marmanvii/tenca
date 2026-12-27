use super::*;
use crate::tr;

pub(super) fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    if total >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            total / 3600,
            (total % 3600) / 60,
            total % 60
        )
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

pub fn note_line(note: &Note) -> String {
    let mut lines = note.text.lines();
    let first = lines.next().unwrap_or("");
    let mut out = format!("- `{}` {}", clock(note.at), first);
    for line in lines {
        out.push_str("\n  ");
        out.push_str(line);
    }
    out
}

pub fn transcript_line(line: &Line) -> String {
    let who = speaker_name(line.channel, line.speaker);
    format!("**{who}** `{}` · {}", clock(line.at), line.text)
}

/// Rewrite the Notes section in place, leaving front matter and other sections alone.
pub fn write_notes(path: &Path, notes: &[Note]) -> Result<()> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't read the meeting file at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )
    })?;
    let lines: Vec<&str> = text.lines().collect();
    let body = notes.iter().map(note_line).collect::<Vec<_>>().join("\n");

    let notes_start = lines.iter().position(|line| line.trim_end() == "## Notes");
    let next_section = notes_start.and_then(|start| {
        lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .find(|(_, line)| line.trim_end().starts_with("## "))
            .map(|(index, _)| index)
    });

    let mut out = String::with_capacity(text.len() + body.len());
    match notes_start {
        Some(start) => {
            for line in &lines[..=start] {
                out.push_str(line);
                out.push('\n');
            }
            out.push('\n');
            if !body.is_empty() {
                out.push_str(&body);
                out.push('\n');
                out.push('\n');
            }
            if let Some(next) = next_section {
                for line in &lines[next..] {
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
        None => match lines
            .iter()
            .position(|line| line.trim_end() == "## Transcript")
        {
            Some(transcript) => {
                for line in &lines[..transcript] {
                    out.push_str(line);
                    out.push('\n');
                }
                out.push_str("## Notes\n\n");
                if !body.is_empty() {
                    out.push_str(&body);
                    out.push('\n');
                    out.push('\n');
                }
                for line in &lines[transcript..] {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            None => {
                out.push_str(text.trim_end());
                out.push_str("\n\n## Notes\n");
                if !body.is_empty() {
                    out.push('\n');
                    out.push_str(&body);
                    out.push('\n');
                }
            }
        },
    }
    std::fs::write(path, out).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't save the meeting file at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )
    })?;
    Ok(())
}

pub fn add_note(path: &Path, at: f64, text: &str) -> Result<()> {
    let mut notes = read(path)?.notes;
    notes.push(Note {
        at,
        text: text.trim().to_string(),
    });
    notes.sort_by(|a, b| a.at.total_cmp(&b.at));
    write_notes(path, &notes)
}

pub fn update_note(path: &Path, index: usize, text: &str) -> Result<()> {
    let mut notes = read(path)?.notes;
    if let Some(note) = notes.get_mut(index) {
        note.text = text.trim().to_string();
    }
    write_notes(path, &notes)
}

pub fn remove_note(path: &Path, index: usize) -> Result<()> {
    let mut notes = read(path)?.notes;
    if index < notes.len() {
        notes.remove(index);
    }
    write_notes(path, &notes)
}

/// Put a note back at `index`; restores a removed note for undo.
pub fn insert_note(path: &Path, index: usize, note: Note) -> Result<()> {
    let mut notes = read(path)?.notes;
    notes.insert(index.min(notes.len()), note);
    write_notes(path, &notes)
}

/// Write the Summary section and record which model produced it.
pub fn write_summary(path: &Path, markdown: &str, model: &str) -> Result<()> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't read the meeting file at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )
    })?;
    let mut lines: Vec<String> = text.lines().map(|line| line.to_string()).collect();
    let body = markdown.trim();

    if lines
        .first()
        .map(|line| line.trim() == "---")
        .unwrap_or(false)
    {
        if let Some(close) = lines
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, line)| line.trim() == "---")
            .map(|(index, _)| index)
        {
            let key = format!("summary_model: {}", model.trim());
            if let Some(existing) = lines[..close]
                .iter()
                .position(|line| line.starts_with("summary_model:"))
            {
                lines[existing] = key;
            } else {
                lines.insert(close, key);
            }
        }
    }

    if let Some(start) = lines.iter().position(|line| line.trim() == "## Summary") {
        // Summaries have their own ## subheadings (Overview, Decisions, ...),
        // so only the fixed meeting sections end the Summary section.
        let end = lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .find(|(_, line)| matches!(line.trim(), "## Notes" | "## Transcript"))
            .map(|(index, _)| index)
            .unwrap_or(lines.len());
        let mut replacement = vec![String::new()];
        if !body.is_empty() {
            replacement.extend(body.lines().map(str::to_string));
            replacement.push(String::new());
        }
        lines.splice(start + 1..end, replacement);
    } else if !body.is_empty() {
        while lines.last().map(|line| line.is_empty()).unwrap_or(false) {
            lines.pop();
        }
        lines.push(String::new());
        lines.push("## Summary".to_string());
        lines.push(String::new());
        lines.extend(body.lines().map(str::to_string));
    }

    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(path, out).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't save the meeting file at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )
    })?;
    Ok(())
}

fn set_front_matter(path: &Path, key: &str, value: Option<&str>) -> Result<()> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't read the meeting file at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )
    })?;
    let mut lines: Vec<String> = text.lines().map(|line| line.to_string()).collect();
    if lines
        .first()
        .map(|line| line.trim() == "---")
        .unwrap_or(false)
    {
        let close = lines
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, line)| line.trim() == "---")
            .map(|(index, _)| index);
        if let Some(close) = close {
            let prefix = format!("{key}:");
            let existing = lines[..close]
                .iter()
                .position(|line| line.starts_with(&prefix));
            match (existing, value) {
                (Some(index), Some(value)) => {
                    lines[index] = format!("{key}: {}", value.trim());
                }
                (None, Some(value)) => {
                    lines.insert(close, format!("{key}: {}", value.trim()));
                }
                (Some(index), None) => {
                    lines.remove(index);
                }
                (None, None) => return Ok(()),
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(path, out).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't save the meeting file at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )
    })?;
    Ok(())
}

/// Record the meeting language in the front matter.
pub fn write_language(path: &Path, language: &str) -> Result<()> {
    let language = language.trim();
    if language.is_empty() {
        return Ok(());
    }
    set_front_matter(path, "language", Some(language))
}

/// Record or clear the explicit summary language in the front matter.
pub fn write_summary_language(path: &Path, language: Option<&str>) -> Result<()> {
    let language = language.map(str::trim).filter(|value| !value.is_empty());
    set_front_matter(path, "summary_language", language)
}
