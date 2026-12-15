//! Paths and shell integration that differ between macOS and Linux.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const MACOS: bool = cfg!(target_os = "macos");

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

/// Where the app keeps its config, lock and log.
#[cfg(target_os = "macos")]
pub fn support_dir() -> PathBuf {
    home().join("Library/Application Support/Tenca")
}

#[cfg(target_os = "linux")]
pub fn support_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("tenca"),
        _ => home().join(".config/tenca"),
    }
}

pub fn documents_dir() -> PathBuf {
    home().join("Documents/Tenca")
}

/// Opens a file, folder or URL with the desktop's default handler.
pub fn open(path: impl AsRef<std::ffi::OsStr>) {
    let target = path.as_ref();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(target).spawn();
    #[cfg(not(target_os = "macos"))]
    let _ = Command::new("xdg-open").arg(target).spawn();
}

/// Shows a file in the file manager.
pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        open(folder);
    }
}

/// Copies text to the system clipboard.
pub fn copy(text: &str) {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(not(target_os = "macos"))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];

    for (program, args) in candidates {
        let Ok(mut child) = Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        // wl-copy and xclip fork a server; waiting keeps the pipe open until
        // the text is handed over.
        let _ = child.wait();
        return;
    }
}
