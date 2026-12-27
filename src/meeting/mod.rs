//! Reading a meeting file back. One markdown file, sections found by heading.

use crate::errors;
use anyhow::{anyhow, Result};
use std::path::Path;

mod notes;
mod parser;
#[cfg(test)]
mod tests;

pub use notes::{
    add_note, insert_note, note_line, remove_note, transcript_line, update_note, write_language,
    write_notes, write_summary, write_summary_language,
};
pub use parser::{active_line, parse, read};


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

/// Display label for a speaker; the stored names stay English.
pub fn speaker_label(channel: usize, speaker: Option<usize>) -> String {
    if channel == 0 {
        crate::tr!("You")
    } else if let Some(number) = speaker {
        crate::tr!("Them {number}", number = number)
    } else {
        crate::tr!("Them")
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
    /// Language detected from the transcript, as a short code such as `en` or `es`.
    pub language: Option<String>,
    /// Explicit summary language chosen in the summary view; `None` follows the meeting.
    pub summary_language: Option<String>,
    pub lines: Vec<Line>,
    pub notes: Vec<Note>,
    pub summary: Option<Summary>,
}
