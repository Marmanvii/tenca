//! Reading a meeting file back. One markdown file, sections found by heading.

use crate::errors;
use anyhow::{anyhow, Result};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: f64,
    pub channel: usize,
    /// Remote speaker number (1-based) for system audio; `None` means `Them`.
    pub speaker: Option<usize>,
    pub text: String,
}

pub fn speaker_name(channel: usize, speaker: Option<usize>) -> String {
    if channel == 0 {
        "You".to_string()
    } else if let Some(number) = speaker {
        format!("Them {number}")
    } else {
        "Them".to_string()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub at: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub markdown: String,
    pub model: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Meeting {
    pub title: String,
    pub started: String,
    pub duration: Option<u64>,
    pub lines: Vec<Line>,
    pub notes: Vec<Note>,
    pub summary: Option<Summary>,
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

fn parse_clock(text: &str) -> Option<f64> {
    let mut parts = text.split(':').map(|part| part.parse::<f64>().ok());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Some(m)), Some(Some(s)), None) => Some(m * 60.0 + s),
        (Some(Some(h)), Some(Some(m)), Some(Some(s))) => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

/// `**You** `00:12` · 14:03 · text`, with `**Them 1**` or `**Them**` for the
/// system channel and the wall clock optional.
fn parse_line(text: &str) -> Option<Line> {
    let rest = text.strip_prefix("**")?;
    let (who, rest) = rest.split_once("**")?;
    let (channel, speaker) = if who == "You" {
        (0, None)
    } else if who == "Them" {
        (1, None)
    } else if let Some(number) = who.strip_prefix("Them ").and_then(|value| value.parse::<usize>().ok()).filter(|number| *number > 0) {
        (1, Some(number))
    } else {
        return None;
    };
    let (stamp, rest) = rest.split_once('`')?.1.split_once('`')?;
    let at = parse_clock(stamp)?;
    let rest = rest.trim_start_matches([' ', '·']);
    let body = match rest.split_once(" · ") {
        Some((_wall, body)) => body,
        None => rest,
    };
    Some(Line {
        at,
        channel,
        speaker,
        text: body.trim().to_string(),
    })
}

fn parse_note(text: &str) -> Option<Note> {
    let rest = text.strip_prefix("- ")?;
    let (stamp, body) = rest.strip_prefix('`')?.split_once('`')?;
    let at = parse_clock(stamp)?;
    Some(Note {
        at,
        text: body.trim_start_matches([' ', '·']).trim().to_string(),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    None,
    Notes,
    Transcript,
    Summary,
}

pub fn parse(text: &str) -> Meeting {
    let mut meeting = Meeting::default();
    let mut section = Section::None;
    let mut summary = String::new();
    let mut front = false;
    let mut front_done = false;

    for line in text.lines() {
        let trimmed = line.trim_end();

        if !front_done {
            if trimmed == "---" {
                if front {
                    front_done = true;
                    continue;
                }
                front = true;
                continue;
            }
            if front {
                if let Some((key, value)) = trimmed.split_once(": ") {
                    match key {
                        "title" => meeting.title = value.trim().to_string(),
                        "started" => meeting.started = value.trim().to_string(),
                        "duration" => meeting.duration = value.trim().parse().ok(),
                        "summary_model" => {
                            let model = value.trim().to_string();
                            if !model.is_empty() {
                                meeting.summary.get_or_insert_with(Summary::default).model =
                                    Some(model);
                            }
                        }
                        _ => {}
                    }
                }
                continue;
            }
        }

        match trimmed {
            "## Notes" => {
                section = Section::Notes;
                continue;
            }
            "## Transcript" => {
                section = Section::Transcript;
                continue;
            }
            "## Summary" => {
                section = Section::Summary;
                continue;
            }
            _ => {}
        }

        match section {
            Section::Notes => {
                if let Some(note) = parse_note(trimmed) {
                    meeting.notes.push(note);
                }
            }
            Section::Transcript => {
                if let Some(line) = parse_line(trimmed) {
                    meeting.lines.push(line);
                }
            }
            Section::Summary => {
                summary.push_str(trimmed);
                summary.push('\n');
            }
            Section::None => {
                if let Some(line) = parse_line(trimmed) {
                    meeting.lines.push(line);
                }
            }
        }
    }

    let summary = summary.trim();
    if !summary.is_empty() {
        let entry = meeting.summary.get_or_insert_with(Summary::default);
        entry.markdown = summary.to_string();
    }
    meeting
}

pub fn read(path: &Path) -> Result<Meeting> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        anyhow!(
            "Couldn't read the meeting file at {}: {}.",
            path.display(),
            errors::io_problem(&err)
        )
    })?;
    Ok(parse(&text))
}

/// Index of the line active at `position` seconds, using each line's recorded start time.
pub fn active_line(lines: &[Line], position: f64) -> Option<usize> {
    if !position.is_finite() || position < 0.0 {
        return None;
    }
    let mut ordered: Vec<(usize, f64)> = lines
        .iter()
        .enumerate()
        .map(|(index, line)| (index, line.at))
        .collect();
    ordered.sort_by(|a, b| a.1.total_cmp(&b.1));
    ordered
        .iter()
        .rev()
        .find(|(_, at)| *at <= position)
        .map(|(index, _)| *index)
}

pub fn note_line(note: &Note) -> String {
    format!("- `{}` {}", clock(note.at), note.text)
}

pub fn transcript_line(line: &Line) -> String {
    let who = speaker_name(line.channel, line.speaker);
    format!("**{who}** `{}` · {}", clock(line.at), line.text)
}


/// Rewrite the Notes section in place, leaving front matter and other sections alone.
pub fn write_notes(path: &Path, notes: &[Note]) -> Result<()> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        anyhow!(
            "Couldn't read the meeting file at {}: {}.",
            path.display(),
            errors::io_problem(&err)
        )
    })?;
    let lines: Vec<&str> = text.lines().collect();
    let body = notes
        .iter()
        .map(note_line)
        .collect::<Vec<_>>()
        .join("\n");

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
        None => match lines.iter().position(|line| line.trim_end() == "## Transcript") {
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
            "Couldn't save the meeting file at {}: {}.",
            path.display(),
            errors::io_problem(&err)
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
            "Couldn't read the meeting file at {}: {}.",
            path.display(),
            errors::io_problem(&err)
        )
    })?;
    let mut lines: Vec<String> = text.lines().map(|line| line.to_string()).collect();
    let body = markdown.trim();

    if lines.first().map(|line| line.trim() == "---").unwrap_or(false) {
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
            "Couldn't save the meeting file at {}: {}.",
            path.display(),
            errors::io_problem(&err)
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: &str = "---\ntitle: Budget review\nstarted: 2026-12-10 15:44\n---\n\n\
        **Them** `00:02` · 15:44 · Punto uno.\n\
        **You** `00:08` · 15:44 · Punto dos.\n";

    const NEW: &str = "---\ntitle: Budget: review\nstarted: 2026-12-10 15:44\nduration: 2520\n\
        summary_model: local\n---\n\n## Notes\n- `12:47` We can decide.\n\n\
        ## Transcript\n**Them** `00:02` · 15:44 · Punto uno.\n\n\
        ## Summary\n### Decisions\n1. Freeze hiring.\n";

    #[test]
    fn reads_files_without_sections() {
        let meeting = parse(OLD);
        assert_eq!(meeting.title, "Budget review");
        assert_eq!(meeting.lines.len(), 2);
        assert_eq!(meeting.lines[0].channel, 1);
        assert_eq!(meeting.lines[1].text, "Punto dos.");
        assert!(meeting.notes.is_empty());
        assert!(meeting.summary.is_none());
    }

    #[test]
    fn reads_the_sectioned_format() {
        let meeting = parse(NEW);
        assert_eq!(meeting.title, "Budget: review");
        assert_eq!(meeting.duration, Some(2520));
        assert_eq!(meeting.lines.len(), 1);
        assert_eq!(meeting.notes.len(), 1);
        assert_eq!(meeting.notes[0].at, 767.0);
        assert_eq!(meeting.notes[0].text, "We can decide.");
        assert!(meeting.summary.unwrap().markdown.contains("Freeze hiring"));
    }

    #[test]
    fn sections_can_be_reordered() {
        let text = "---\ntitle: Reordered\n---\n\n## Summary\nDone.\n\n\
            ## Transcript\n**You** `01:00` · hi\n\n## Notes\n- `00:10` note\n";
        let meeting = parse(text);
        assert_eq!(meeting.lines.len(), 1);
        assert_eq!(meeting.lines[0].at, 60.0);
        assert_eq!(meeting.notes.len(), 1);
        assert!(meeting.summary.unwrap().markdown.contains("Done."));
    }

    #[test]
    fn lines_without_wall_clock_still_parse() {
        let line = parse_line("**Them** `01:02` · plain text").unwrap();
        assert_eq!(line.at, 62.0);
        assert_eq!(line.text, "plain text");
    }

    #[test]
    fn speaker_labels_round_trip_and_keep_plain_them() {
        let plain = parse_line("**Them** `00:04` · hello").unwrap();
        assert_eq!(plain.channel, 1);
        assert_eq!(plain.speaker, None);
        assert_eq!(speaker_name(plain.channel, plain.speaker), "Them");
        let numbered = parse_line("**Them 2** `00:06` · hola").unwrap();
        assert_eq!(numbered.channel, 1);
        assert_eq!(numbered.speaker, Some(2));
        assert_eq!(transcript_line(&numbered), "**Them 2** `00:06` · hola");
        assert_eq!(speaker_name(0, None), "You");
        assert_eq!(speaker_name(1, Some(1)), "Them 1");
    }

    #[test]
    fn writes_lines_back_in_the_same_shape() {
        let line = Line {
            at: 62.0,
            channel: 0,
            speaker: None,
            text: "hello".to_string(),
        };
        assert_eq!(transcript_line(&line), "**You** `01:02` · hello");
        assert_eq!(
            note_line(&Note {
                at: 767.0,
                text: "decide".to_string()
            }),
            "- `12:47` decide"
        );
    }

    #[test]
    fn active_line_follows_recorded_start_times() {
        let lines = vec![
            Line {
                at: 1.0,
                channel: 0,
            speaker: None,
                text: "one".to_string(),
            },
            Line {
                at: 3.0,
                channel: 1,
            speaker: None,
                text: "two".to_string(),
            },
            Line {
                at: 5.0,
                channel: 0,
            speaker: None,
                text: "three".to_string(),
            },
        ];
        assert_eq!(active_line(&lines, 0.5), None);
        assert_eq!(active_line(&lines, 1.0), Some(0));
        assert_eq!(active_line(&lines, 2.9), Some(0));
        assert_eq!(active_line(&lines, 3.0), Some(1));
        assert_eq!(active_line(&lines, 12.0), Some(2));
        assert_eq!(active_line(&lines, f64::NAN), None);
    }

    #[test]
    fn active_line_handles_out_of_order_timestamps() {
        let lines = vec![
            Line {
                at: 4.0,
                channel: 1,
            speaker: None,
                text: "later".to_string(),
            },
            Line {
                at: 2.0,
                channel: 0,
            speaker: None,
                text: "earlier".to_string(),
            },
        ];
        assert_eq!(active_line(&lines, 1.0), None);
        assert_eq!(active_line(&lines, 2.0), Some(1));
        assert_eq!(active_line(&lines, 4.0), Some(0));
    }

    #[test]
    fn notes_can_be_added_edited_and_removed_without_touching_the_rest() {
        let dir = std::env::temp_dir().join("tenca-notes-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.md");
        std::fs::write(
            &path,
            "---\ntitle: Notes test\nstarted: 2026-12-10 15:50\n---\n\n\
             ## Notes\n\n## Transcript\n**You** `00:01` · 15:50 · hello\n\n\
             ## Summary\nDone.\n",
        )
        .unwrap();

        add_note(&path, 90.0, "second note").unwrap();
        add_note(&path, 10.0, "first note").unwrap();
        let meeting = read(&path).unwrap();
        assert_eq!(meeting.notes.len(), 2);
        assert_eq!(meeting.notes[0].text, "first note");
        assert_eq!(meeting.notes[1].at, 90.0);
        assert_eq!(meeting.lines.len(), 1);
        assert_eq!(meeting.lines[0].text, "hello");
        assert!(meeting.summary.unwrap().markdown.contains("Done."));
        assert_eq!(meeting.title, "Notes test");

        update_note(&path, 0, "edited note").unwrap();
        assert_eq!(read(&path).unwrap().notes[0].text, "edited note");

        remove_note(&path, 0).unwrap();
        let meeting = read(&path).unwrap();
        assert_eq!(meeting.notes.len(), 1);
        assert_eq!(meeting.notes[0].text, "second note");
        assert_eq!(meeting.lines.len(), 1);
    }

    #[test]
    fn write_notes_adds_a_section_to_old_files() {
        let dir = std::env::temp_dir().join("tenca-notes-old-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.md");
        std::fs::write(
            &path,
            "---\ntitle: Old\n---\n\n**You** `00:05` · hi\n",
        )
        .unwrap();
        add_note(&path, 5.0, "a note").unwrap();
        let meeting = read(&path).unwrap();
        assert_eq!(meeting.notes.len(), 1);
        assert_eq!(meeting.lines.len(), 1);
    }


    #[test]
    fn summary_is_written_with_its_model() {
        let dir = std::env::temp_dir().join("tenca-summary-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("meeting.md");
        std::fs::write(
            &path,
            "---\ntitle: Budget\nstarted: 2026-12-10 15:50\n---\n\n\
             ## Notes\n- `00:30` note\n\n## Transcript\n**You** `00:01` · hi\n",
        )
        .unwrap();

        write_summary(&path, "### Decisions\n- Freeze hiring.", "test/model").unwrap();
        let meeting = read(&path).unwrap();
        assert_eq!(meeting.title, "Budget");
        assert_eq!(meeting.notes.len(), 1);
        assert_eq!(meeting.lines.len(), 1);
        let summary = meeting.summary.unwrap();
        assert!(summary.markdown.contains("Freeze hiring"));
        assert_eq!(summary.model.as_deref(), Some("test/model"));

        write_summary(&path, "### Follow-ups\n- Send sheet.", "other/model").unwrap();
        let meeting = read(&path).unwrap();
        let summary = meeting.summary.unwrap();
        assert!(summary.markdown.contains("Send sheet"));
        assert!(!summary.markdown.contains("Freeze hiring"));
        assert_eq!(summary.model.as_deref(), Some("other/model"));
        assert_eq!(meeting.lines.len(), 1);
        assert_eq!(meeting.notes.len(), 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("summary_model:").count(), 1);
        assert_eq!(text.matches("## Summary").count(), 1);
    }

    #[test]
    fn summary_rewrite_replaces_all_of_its_subheadings() {
        let dir = std::env::temp_dir().join("tenca-summary-headings-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("meeting.md");
        std::fs::write(
            &path,
            "---\ntitle: Budget\nstarted: 2026-12-10 15:50\n---\n\n\
             ## Notes\n- `00:30` note\n\n## Transcript\n**You** `00:01` · hi\n",
        )
        .unwrap();

        write_summary(
            &path,
            "## Overview\nOld overview\n\n## Decisions\n- Old decision\n",
            "m1",
        )
        .unwrap();
        write_summary(
            &path,
            "## Overview\nNew overview\n\n## Follow-ups\n- [ ] New task\n",
            "m2",
        )
        .unwrap();
        let meeting = read(&path).unwrap();
        let summary = meeting.summary.unwrap();
        assert!(summary.markdown.contains("New overview"));
        assert!(summary.markdown.contains("New task"));
        assert!(!summary.markdown.contains("Old overview"));
        assert!(!summary.markdown.contains("Old decision"));
        assert_eq!(meeting.notes.len(), 1);
        assert_eq!(meeting.lines.len(), 1);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("## Summary").count(), 1);
        assert_eq!(text.matches("## Overview").count(), 1);
    }

    #[test]
    fn summary_rewrite_before_another_section_leaves_it_intact() {
        let dir = std::env::temp_dir().join("tenca-summary-reordered-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("meeting.md");
        std::fs::write(
            &path,
            "---\ntitle: Reordered\n---\n\n## Summary\n## Overview\nOld.\n\n\
             ## Transcript\n**You** `01:00` · hi\n\n## Notes\n- `00:10` note\n",
        )
        .unwrap();
        write_summary(&path, "## Overview\nNew.", "m").unwrap();
        let meeting = read(&path).unwrap();
        let summary = meeting.summary.unwrap();
        assert!(summary.markdown.contains("New."));
        assert!(!summary.markdown.contains("Old."));
        assert_eq!(meeting.lines.len(), 1);
        assert_eq!(meeting.notes.len(), 1);
    }

    #[test]
    fn insert_note_restores_a_removed_note_at_its_index() {
        let dir = std::env::temp_dir().join("tenca-insert-note-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.md");
        std::fs::write(
            &path,
            "---\ntitle: Notes test\nstarted: 2026-12-10 15:50\n---\n\n## Notes\n\n## Transcript\n**You** `00:01` · hi\n",
        )
        .unwrap();

        add_note(&path, 10.0, "first").unwrap();
        add_note(&path, 20.0, "second").unwrap();
        let removed = read(&path).unwrap().notes[0].clone();
        remove_note(&path, 0).unwrap();
        insert_note(&path, 0, removed.clone()).unwrap();
        let meeting = read(&path).unwrap();
        assert_eq!(meeting.notes.len(), 2);
        assert_eq!(meeting.notes[0], removed);
        assert_eq!(meeting.notes[1].text, "second");

        // An index past the end appends instead of panicking.
        insert_note(&path, 99, Note { at: 30.0, text: "third".to_string() }).unwrap();
        assert_eq!(read(&path).unwrap().notes.last().unwrap().text, "third");
    }

}
