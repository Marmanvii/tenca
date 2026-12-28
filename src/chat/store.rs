//! Local sidecar storage for meeting chat threads.

use super::{ChatMessage, ChatThread};
use crate::errors;
use crate::tr;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct SavedChat {
    version: u32,
    messages: Vec<ChatMessage>,
}

pub fn load(path: &Path) -> Result<ChatThread> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ChatThread::default());
        }
        Err(err) => {
            return Err(anyhow!(
                "{}",
                tr!(
                    "Couldn't read the chat history at {path}: {reason}.",
                    path = path.display(),
                    reason = errors::io_problem(&err)
                )
            ));
        }
    };
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
        anyhow!(
            "{}",
            tr!(
                "The chat history at {path} couldn't be read because the file is malformed.",
                path = path.display()
            )
        )
    })?;
    let version = value
        .get("version")
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    if version != VERSION as u64 {
        return Err(anyhow!(
            "{}",
            tr!(
                "The chat history at {path} uses an unsupported version ({version}).",
                path = path.display(),
                version = version
            )
        ));
    }
    let saved: SavedChat = serde_json::from_value(value).map_err(|_| {
        anyhow!(
            "{}",
            tr!(
                "The chat history at {path} couldn't be read because the file is malformed.",
                path = path.display()
            )
        )
    })?;
    Ok(ChatThread {
        messages: saved.messages,
    })
}

pub fn save(path: &Path, thread: &ChatThread) -> Result<()> {
    let saved = SavedChat {
        version: VERSION,
        messages: thread.messages.clone(),
    };
    let text = serde_json::to_string_pretty(&saved).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't save the chat history at {path}: {reason}.",
                path = path.display(),
                reason = err
            )
        )
    })?;
    std::fs::write(path, text).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't save the chat history at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )
    })
}

pub fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(anyhow!(
            "{}",
            tr!(
                "Couldn't delete the chat history at {path}: {reason}.",
                path = path.display(),
                reason = errors::io_problem(&err)
            )
        )),
    }
}

pub fn clear(path: &Path) -> Result<()> {
    remove(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::ChatRole;

    fn temp_path(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("meeting.chat.json")
    }

    #[test]
    fn missing_file_loads_empty_and_round_trips() {
        let path = temp_path("tenca-chat-store-roundtrip");
        assert_eq!(load(&path).unwrap(), ChatThread::default());
        let mut thread = ChatThread::default();
        thread.push_pair("What did we decide?", "Pause hiring [00:24].");
        save(&path, &thread).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"version\": 1"));
        assert_eq!(load(&path).unwrap(), thread);
        remove(&path).unwrap();
        assert_eq!(load(&path).unwrap(), ChatThread::default());
        remove(&path).unwrap();
    }

    #[test]
    fn malformed_and_unsupported_files_are_reported() {
        let path = temp_path("tenca-chat-store-errors");
        std::fs::write(&path, "not json").unwrap();
        assert!(load(&path).is_err());
        std::fs::write(&path, r#"{"version": 2, "messages": []}"#).unwrap();
        let error = load(&path).unwrap_err().to_string();
        assert!(error.contains("version"), "{error}");
        std::fs::write(
            &path,
            r#"{"version": 1, "messages": [{"role": "user", "content": "hi"}]}"#,
        )
        .unwrap();
        let thread = load(&path).unwrap();
        assert_eq!(thread.messages.len(), 1);
        assert_eq!(thread.messages[0].role, ChatRole::User);
    }
}
