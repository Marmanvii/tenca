//! Transcript files. Replaced by the SQLite store in M4.

use anyhow::Result;
use std::path::PathBuf;

fn support_dir() -> PathBuf {
    crate::platform::support_dir()
}

pub fn save_last(text: &str) -> Result<()> {
    let dir = support_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("last-transcript.txt"), text)?;
    Ok(())
}
