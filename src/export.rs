//! Clipboard copies and file exports of a meeting.

use crate::meeting::Meeting;
use crate::tr;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    Transcript,
    Summary,
}

impl ExportKind {
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Transcript => "transcript",
            Self::Summary => "summary",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Transcript => "transcript",
            Self::Summary => "summary",
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Transcript => tr!("transcript"),
            Self::Summary => tr!("summary"),
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Transcript => "txt",
            Self::Summary => "md",
        }
    }

    pub fn save_label(self) -> String {
        match self {
            Self::Transcript => tr!("Save .txt"),
            Self::Summary => tr!("Save .md"),
        }
    }

    pub fn text(self, meeting: &Meeting) -> String {
        match self {
            Self::Transcript => transcript_text(meeting),
            Self::Summary => summary_markdown(meeting),
        }
    }
}

pub fn transcript_text(meeting: &Meeting) -> String {
    let mut out = String::new();
    let title = meeting.title.trim();
    if !title.is_empty() {
        out.push_str(title);
        out.push_str("\n\n");
    }
    for line in &meeting.lines {
        let who = crate::meeting::speaker_name(line.channel, line.speaker);
        out.push_str(&format!(
            "{who} [{}] {}\n",
            clock(line.at),
            line.text.trim()
        ));
    }
    let out = out.trim_end().to_string();
    if out.is_empty() {
        out
    } else {
        format!("{out}\n")
    }
}

/// The summary as Markdown, with the meeting title as its top heading.
pub fn summary_markdown(meeting: &Meeting) -> String {
    let markdown = meeting
        .summary
        .as_ref()
        .map(|summary| summary.markdown.trim())
        .unwrap_or("");
    if markdown.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let title = meeting.title.trim();
    if !title.is_empty() {
        out.push_str("# ");
        out.push_str(title);
        out.push_str("\n\n");
    }
    out.push_str(markdown);
    out.push('\n');
    out
}

pub fn path(meeting: &Path, kind: ExportKind) -> PathBuf {
    let stem = meeting
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "meeting".to_string());
    meeting.with_file_name(format!("{stem}.{}.{}", kind.suffix(), kind.extension()))
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::{Line, Summary};

    fn sample() -> Meeting {
        Meeting {
            title: "Budget review".to_string(),
            started: "2026-12-15 14:37".to_string(),
            duration: None,
            language: None,
            summary_language: None,
            lines: vec![
                Line {
                    at: 2.0,
                    channel: 0,
                    speaker: None,
                    text: "Hola a todos.".to_string(),
                },
                Line {
                    at: 65.0,
                    channel: 1,
                    speaker: None,
                    text: "We should freeze hiring.".to_string(),
                },
            ],
            notes: Vec::new(),
            summary: Some(Summary {
                markdown: "## Decisions\n\n**Freeze** hiring.\n- Update the sheet\n".to_string(),
                model: Some("test/model".to_string()),
            }),
        }
    }

    #[test]
    fn transcript_has_speakers_and_timestamps() {
        let text = transcript_text(&sample());
        assert_eq!(
            text,
            "Budget review\n\nYou [00:02] Hola a todos.\nThem [01:05] We should freeze hiring.\n"
        );
    }

    #[test]
    fn transcript_keeps_remote_speaker_numbers() {
        let mut meeting = sample();
        meeting.lines.push(Line {
            at: 70.0,
            channel: 1,
            speaker: Some(2),
            text: "Segundo.".to_string(),
        });
        let text = transcript_text(&meeting);
        assert!(text.contains("Them 2 [01:10] Segundo."), "{text}");
        assert!(
            text.contains("Them [01:05] We should freeze hiring."),
            "{text}"
        );
    }

    #[test]
    fn summary_export_is_markdown() {
        let text = summary_markdown(&sample());
        assert_eq!(
            text,
            "# Budget review\n\n## Decisions\n\n**Freeze** hiring.\n- Update the sheet\n"
        );
    }

    #[test]
    fn export_paths_use_the_meeting_stem() {
        let meeting = Path::new("/tmp/2026-12-15-1437.md");
        assert_eq!(
            path(meeting, ExportKind::Transcript),
            Path::new("/tmp/2026-12-15-1437.transcript.txt")
        );
        assert_eq!(
            path(meeting, ExportKind::Summary),
            Path::new("/tmp/2026-12-15-1437.summary.md")
        );
    }

    #[test]
    fn markdown_headings_and_emphasis_survive() {
        let text = summary_markdown(&sample());
        assert!(text.contains("## Decisions"));
        assert!(text.contains("**Freeze** hiring."));
    }

    #[test]
    fn empty_summary_exports_nothing() {
        let mut meeting = sample();
        meeting.summary = None;
        assert_eq!(summary_markdown(&meeting), "");
    }
}
