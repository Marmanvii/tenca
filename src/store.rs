//! Transcript files. Replaced by the SQLite store in M4.

use anyhow::Result;
use std::path::PathBuf;

fn support_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join("Library/Application Support/Tenca")
}

pub fn save_last(text: &str) -> Result<()> {
    let dir = support_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("last-transcript.txt"), text)?;
    Ok(())
}
