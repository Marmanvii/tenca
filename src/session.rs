//! One markdown file per listening session, flushed as lines arrive.

use crate::errors;
use crate::tr;
use anyhow::{anyhow, Result};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub title: String,
    pub duration_secs: Option<u64>,
    pub transcript_lines: usize,
    pub has_summary: bool,
}

pub fn list() -> Vec<Entry> {
    list_in(&directory())
}

pub fn list_in(dir: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    if let Ok(read) = std::fs::read_dir(&dir) {
        for item in read.flatten() {
            let path = item.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                continue;
            }
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default();
            // Saved summary exports (`<meeting>.summary.md`) sit beside the
            // meeting file; they are not meetings.
            if name.ends_with(".summary") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let parsed = crate::meeting::parse(&text);
            let title = if parsed.title.trim().is_empty() {
                name.clone()
            } else {
                parsed.title.trim().to_string()
            };
            let duration_secs = parsed
                .duration
                .filter(|seconds| *seconds > 0)
                .or_else(|| audio_duration(&path));
            let transcript_lines = parsed.lines.len();
            let has_summary = parsed
                .summary
                .as_ref()
                .is_some_and(|summary| !summary.markdown.trim().is_empty());
            entries.push(Entry {
                name,
                path,
                title,
                duration_secs,
                transcript_lines,
                has_summary,
            });
        }
    }
    entries.sort_by(|a, b| b.name.cmp(&a.name));
    entries
}

pub fn title_of(path: &Path) -> String {
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    for line in text.lines().take(6) {
        if let Some(title) = line.strip_prefix("title: ") {
            return title.trim().to_string();
        }
    }
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default()
}

pub fn set_title(path: &Path, title: &str) -> Result<()> {
    let text = std::fs::read_to_string(path).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't read the meeting file: {reason}.",
                reason = errors::io_problem(&err)
            )
        )
    })?;
    let mut out = String::with_capacity(text.len());
    let mut replaced = false;
    for line in text.lines() {
        if !replaced && line.starts_with("title: ") {
            out.push_str("title: ");
            out.push_str(title.trim());
            replaced = true;
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    std::fs::write(path, out).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't save the title: {reason}.",
                reason = errors::io_problem(&err)
            )
        )
    })?;
    Ok(())
}

pub fn search(query: &str) -> Vec<Entry> {
    search_in(&directory(), query)
}

pub fn search_in(dir: &Path, query: &str) -> Vec<Entry> {
    let needle = query.trim().to_lowercase();
    let entries = list_in(dir);
    if needle.is_empty() {
        return entries;
    }
    entries
        .into_iter()
        .filter(|entry| {
            entry.title.to_lowercase().contains(&needle)
                || std::fs::read_to_string(&entry.path)
                    .map(|text| text.to_lowercase().contains(&needle))
                    .unwrap_or(false)
        })
        .collect()
}

pub fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| text.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

pub struct Session {
    path: PathBuf,
    started: OffsetDateTime,
}

fn clock(seconds: f64) -> String {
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

pub fn directory() -> PathBuf {
    crate::platform::documents_dir()
}

pub fn audio_path(meeting: &Path) -> PathBuf {
    meeting.with_extension("wav")
}

fn audio_duration(meeting: &Path) -> Option<u64> {
    let reader = hound::WavReader::open(audio_path(meeting)).ok()?;
    let spec = reader.spec();
    if spec.sample_rate == 0 {
        return None;
    }
    let seconds = reader.duration() as f64 / spec.sample_rate as f64;
    (seconds > 0.0).then_some(seconds.round() as u64)
}

pub fn chat_path(meeting: &Path) -> PathBuf {
    meeting.with_extension("chat.json")
}

impl Session {
    pub fn create() -> Result<Self> {
        Self::create_in(directory())
    }

    pub fn create_in(dir: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&dir).map_err(|err| {
            anyhow!(
                "{}",
                tr!(
                    "Couldn't create the meeting folder at {path}: {reason}.",
                    path = dir.display(),
                    reason = errors::io_problem(&err)
                )
            )
        })?;
        let started = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let stem = format!(
            "{:04}-{:02}-{:02}-{:02}{:02}{:02}",
            started.year(),
            u8::from(started.month()),
            started.day(),
            started.hour(),
            started.minute(),
            started.second()
        );
        let mut path = dir.join(format!("{stem}.md"));
        let mut attempt = 2;
        while path.exists() {
            path = dir.join(format!("{stem}-{attempt}.md"));
            attempt += 1;
        }
        let mut file = File::create(&path).map_err(|err| {
            anyhow!(
                "{}",
                tr!(
                    "Couldn't create the meeting file at {path}: {reason}.",
                    path = path.display(),
                    reason = errors::io_problem(&err)
                )
            )
        })?;
        writeln!(
            file,
            "---\ntitle: Meeting {:02}:{:02}\nstarted: {:04}-{:02}-{:02} {:02}:{:02}\n---\n\n## Notes\n\n## Transcript",
            started.hour(),
            started.minute(),
            started.year(),
            u8::from(started.month()),
            started.day(),
            started.hour(),
            started.minute()
        )
        .map_err(|err| {
            anyhow!(
                "{}",
                tr!(
                    "Couldn't write the meeting file at {path}: {reason}.",
                    path = path.display(),
                    reason = errors::io_problem(&err)
                )
            )
        })?;
        Ok(Self { path, started })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// Human meeting title used while the recording is still in progress.
    pub fn display_title(&self) -> String {
        tr!(
            "Meeting {time}",
            time = format!("{:02}:{:02}", self.started.hour(), self.started.minute())
        )
    }

    pub fn append(
        &mut self,
        channel: usize,
        speaker: Option<usize>,
        at: f64,
        text: &str,
    ) -> Result<()> {
        let who = crate::meeting::speaker_name(channel, speaker);
        let wall = self.started + time::Duration::milliseconds((at * 1000.0) as i64);
        // Open per line: adding a note rewrites the file, so a long-lived handle
        // would keep writing at its old offset.
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.path)
            .map_err(|err| {
                anyhow!(
                    "{}",
                    tr!(
                        "Couldn't write the transcript to {path}: {reason}.",
                        path = self.path.display(),
                        reason = errors::io_problem(&err)
                    )
                )
            })?;
        writeln!(
            file,
            "**{who}** `{}` · {:02}:{:02} · {text}",
            clock(at),
            wall.hour(),
            wall.minute()
        )
        .map_err(|err| {
            anyhow!(
                "{}",
                tr!(
                    "Couldn't write the transcript to {path}: {reason}.",
                    path = self.path.display(),
                    reason = errors::io_problem(&err)
                )
            )
        })?;
        file.flush().map_err(|err| {
            anyhow!(
                "{}",
                tr!(
                    "Couldn't save the transcript to {path}: {reason}.",
                    path = self.path.display(),
                    reason = errors::io_problem(&err)
                )
            )
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_sessions_show_hours() {
        assert_eq!(clock(75.0), "01:15");
        assert_eq!(clock(3599.0), "59:59");
        assert_eq!(clock(3600.0), "1:00:00");
        assert_eq!(clock(4512.0), "1:15:12");
    }

    #[test]
    fn audio_sits_next_to_the_markdown() {
        let meeting = Path::new("/tmp/2026-12-15-1437.md");
        assert_eq!(audio_path(meeting), Path::new("/tmp/2026-12-15-1437.wav"));
    }

    #[test]
    fn chat_sidecar_sits_next_to_the_markdown() {
        let meeting = Path::new("/tmp/2026-12-15-1437.md");
        assert_eq!(
            chat_path(meeting),
            Path::new("/tmp/2026-12-15-1437.chat.json")
        );
    }

    #[test]
    fn search_finds_titles_and_bodies() {
        let dir = std::env::temp_dir().join("tenca-search-test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut budget = Session::create_in(dir.clone()).unwrap();
        budget.append(0, None, 1.0, "the quarterly budget").unwrap();
        let mut hiring = Session::create_in(dir.clone()).unwrap();
        hiring.append(1, None, 1.0, "two engineers").unwrap();
        set_title(hiring.path(), "Hiring plan").unwrap();

        assert_eq!(search_in(&dir, "budget").len(), 1);
        assert_eq!(search_in(&dir, "hiring").len(), 1);
        assert_eq!(search_in(&dir, "").len(), 2);
        assert_eq!(search_in(&dir, "nothing here").len(), 0);
    }

    #[test]
    fn titles_round_trip() {
        let dir = std::env::temp_dir().join("tenca-title-test");
        let _ = std::fs::remove_dir_all(&dir);
        let session = Session::create_in(dir).unwrap();
        assert!(title_of(session.path()).starts_with("Meeting"));
        set_title(session.path(), "Budget review").unwrap();
        assert_eq!(title_of(session.path()), "Budget review");
    }

    #[test]
    fn writes_header_sections_and_lines() {
        let dir = std::env::temp_dir().join("tenca-session-test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create_in(dir.clone()).unwrap();
        session.append(0, None, 1.5, "Hola").unwrap();
        session.append(1, None, 62.0, "Hello").unwrap();
        let text = std::fs::read_to_string(session.path()).unwrap();
        assert!(text.starts_with("---\ntitle: Meeting "));
        assert!(text.contains("## Notes\n\n## Transcript"));
        assert!(text.contains("**You** `00:01`"));
        assert!(text.contains("**Them** `01:02`"));
        assert!(text.contains("Hola"));
        assert!(text.contains("Hello"));
        let meeting = crate::meeting::read(session.path()).unwrap();
        assert!(meeting.notes.is_empty());
        assert_eq!(meeting.lines.len(), 2);
    }

    #[test]
    fn transcript_lines_survive_a_note_rewrite() {
        let dir = std::env::temp_dir().join("tenca-session-notes-test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::create_in(dir).unwrap();
        session.append(0, None, 1.0, "one").unwrap();
        crate::meeting::add_note(session.path(), 2.0, "a note").unwrap();
        session.append(1, None, 3.0, "two").unwrap();
        let meeting = crate::meeting::read(session.path()).unwrap();
        assert_eq!(meeting.lines.len(), 2);
        assert_eq!(meeting.notes.len(), 1);
        assert_eq!(meeting.lines[1].text, "two");
    }

    #[test]
    fn summary_exports_are_not_listed_or_searched() {
        let dir = std::env::temp_dir().join("tenca-summary-export-test");
        let _ = std::fs::remove_dir_all(&dir);
        let mut meeting = Session::create_in(dir.clone()).unwrap();
        meeting.append(0, None, 1.0, "budget notes").unwrap();
        let export = dir.join(format!(
            "{}.summary.md",
            meeting.path().file_stem().unwrap().to_string_lossy()
        ));
        std::fs::write(&export, "# Budget\n\n## Decisions\n- Freeze hiring.\n").unwrap();
        assert_eq!(list_in(&dir).len(), 1);
        assert_eq!(search_in(&dir, "hiring").len(), 0);
        assert_eq!(search_in(&dir, "budget").len(), 1);
    }

    #[test]
    fn entries_carry_list_metadata() {
        let dir = std::env::temp_dir().join("tenca-list-metadata-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("2026-12-10-1500.md");
        std::fs::write(
            &path,
            "---\ntitle: Budget review\nstarted: 2026-12-10 15:00\nduration: 2520\n---\n\n## Transcript\n**You** `00:01` · 15:00 · one\n**Them** `00:02` · 15:00 · two\n\n## Summary\n- Keep the beta small.\n",
        )
        .unwrap();
        let entries = list_in(&dir);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "Budget review");
        assert_eq!(entries[0].duration_secs, Some(2520));
        assert_eq!(entries[0].transcript_lines, 2);
        assert!(entries[0].has_summary);
    }
}
