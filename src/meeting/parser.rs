use super::*;
use crate::tr;

pub(super) fn parse_clock(text: &str) -> Option<f64> {
    let mut parts = text.split(':').map(|part| part.parse::<f64>().ok());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Some(m)), Some(Some(s)), None) => Some(m * 60.0 + s),
        (Some(Some(h)), Some(Some(m)), Some(Some(s))) => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

/// `**You** `00:12` · 14:03 · text`, with `**Them 1**` or `**Them**` for the
/// system channel and the wall clock optional.
pub(super) fn parse_line(text: &str) -> Option<Line> {
    let rest = text.strip_prefix("**")?;
    let (who, rest) = rest.split_once("**")?;
    let (channel, speaker) = if who == "You" {
        (0, None)
    } else if who == "Them" {
        (1, None)
    } else if let Some(number) = who
        .strip_prefix("Them ")
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|number| *number > 0)
    {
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

pub(super) fn parse_note(text: &str) -> Option<Note> {
    let rest = text.strip_prefix("- ")?;
    let (stamp, body) = rest.strip_prefix('`')?.split_once('`')?;
    let at = parse_clock(stamp)?;
    Some(Note {
        at,
        text: body.trim_start_matches([' ', '·']).to_string(),
    })
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Section {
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
                        "language" => {
                            let language = value.trim().to_string();
                            if !language.is_empty() {
                                meeting.language = Some(language);
                            }
                        }
                        "summary_language" => {
                            let language = value.trim().to_string();
                            if !language.is_empty() {
                                meeting.summary_language = Some(language);
                            }
                        }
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
                if let Some(note) = parse_note(line) {
                    meeting.notes.push(note);
                } else if let Some(note) = meeting.notes.last_mut() {
                    if let Some(continuation) = line.strip_prefix("  ") {
                        note.text.push('\n');
                        note.text.push_str(continuation);
                    }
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

    for note in &mut meeting.notes {
        note.text = note.text.trim().to_string();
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
            "{}",
            tr!(
                "Couldn't read the meeting file at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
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
