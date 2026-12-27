//! Local transcription engine, shared with the standalone STT Bridge app.
//!
//! Tenca reads and writes STT Bridge's own config and uses its supervisor, so
//! the config, Python venv, bridge.py and model cache are the same in both
//! apps. If a bridge is already answering on the configured port, Tenca uses
//! it without taking ownership; otherwise it starts one and stops it on exit.

mod cache;
mod core;
mod downloads;
mod llama;
mod python;
mod runtime;

use crate::tr;
pub use cache::{cached_model_ids, model_is_cached};
pub use llama::is_llama_model;
pub use runtime::local_endpoint_port;

use crate::errors;
use anyhow::{anyhow, Context, Result};
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use stt_bridge::config::{self, Config as EngineConfig};
use stt_bridge::supervisor::{Cmd, Supervisor};
use cache::*;
use llama::*;
use python::*;
use runtime::*;

pub use stt_bridge::config::ModelEntry as ModelInfo;

pub fn normalize_model(input: &str) -> String {
    config::normalize_model(input)
}

const HEALTH_CONNECT: Duration = Duration::from_millis(400);
const HEALTH_GLOBAL: Duration = Duration::from_millis(900);
/// Generous enough for a first launch that installs Python packages and
/// downloads a multi-gigabyte checkpoint.
const START_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// The first request may download the selected checkpoint and load it.
const PRIME_TIMEOUT: Duration = Duration::from_secs(45 * 60);

/// Serializes first-time downloader environment setup between model threads.
static ENV_SETUP: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq)]
pub enum EngineState {
    Remote,
    Stopped,
    Starting,
    Running,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DownloadState {
    pub downloaded: u64,
    pub total: u64,
    pub file: String,
}

impl DownloadState {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.downloaded as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }

    pub fn percent(&self) -> u32 {
        (self.fraction() * 100.0).round() as u32
    }

    pub fn bytes_label(&self) -> String {
        if self.total == 0 {
            crate::uninstall::human_size(self.downloaded)
        } else {
            format!(
                "{} / {}",
                crate::uninstall::human_size(self.downloaded),
                crate::uninstall::human_size(self.total)
            )
        }
    }

    pub fn detail(&self) -> String {
        if self.total == 0 {
            return tr!("Preparing download…");
        }
        let file = if self.file.is_empty() {
            String::new()
        } else {
            format!(", {}", self.file)
        };
        format!(
            "{} ({:.0}%){file}",
            self.bytes_label(),
            self.fraction() * 100.0
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EngineStatus {
    /// Endpoint points to the local engine's configured port.
    pub managed: bool,
    /// Endpoint is loopback but not on the engine's configured port.
    pub local_endpoint: bool,
    pub endpoint_port: Option<u16>,
    pub port: u16,
    pub state: EngineState,
    pub running: bool,
    pub owned: bool,
    pub loaded: bool,
    /// Model reported by the running engine, or the configured one.
    pub model: String,
    pub configured_model: String,
    pub phase: String,
    pub error: Option<String>,
    pub download: Option<DownloadState>,
    pub data_dir: PathBuf,
}

impl Default for EngineStatus {
    fn default() -> Self {
        let config = EngineConfig::default();
        Self {
            managed: false,
            local_endpoint: false,
            endpoint_port: None,
            port: config.port,
            state: EngineState::Remote,
            running: false,
            owned: false,
            loaded: false,
            model: config.model.clone(),
            configured_model: config.model,
            phase: String::new(),
            error: None,
            download: None,
            data_dir: PathBuf::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Health {
    model: String,
    loaded: bool,
}

/// llama.cpp release used for GGUF models. It must include the Cohere
/// Transcribe 2.0 support merged in pull request 34034.
const LLAMA_BUILD: &str = "b13358";

struct LlamaProcess {
    child: Child,
    model: String,
}

#[derive(Clone, Copy)]
enum CustomPhase {
    LoadingSpeechModel,
}

impl CustomPhase {
    fn label(self) -> String {
        match self {
            Self::LoadingSpeechModel => tr!("Loading the speech model…"),
        }
    }
}

#[derive(Default)]
struct Shared {
    supervisor: Option<Supervisor>,
    llama: Option<LlamaProcess>,
    lock: Option<File>,
    config: Option<EngineConfig>,
    owned_model: Option<String>,
    /// Shown instead of the supervisor phase while Tenca loads the model.
    custom_phase: Option<CustomPhase>,
    error: Option<String>,
    last_health: Option<Health>,
    /// Per-model downloads started from the Settings list.
    downloads: HashMap<String, DownloadState>,
    download_results: HashMap<String, Result<(), String>>,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Mutex<Shared>>,
    local_managed: Arc<AtomicBool>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llama_models_only_exist_on_windows() {
        let cohere = "ggml-org/cohere-transcribe-2.0-GGUF";
        if cfg!(target_os = "windows") {
            assert!(is_llama_model(cohere));
            assert_eq!(llama_files(cohere).unwrap().len(), 2);
        } else {
            assert!(!is_llama_model(cohere));
        }
    }

    #[test]
    fn loopback_ports_are_detected() {
        assert_eq!(local_endpoint_port("http://127.0.0.1:8477/v1"), Some(8477));
        assert_eq!(local_endpoint_port("http://localhost:8477/v1"), Some(8477));
        assert_eq!(local_endpoint_port("http://[::1]:8477/v1"), Some(8477));
        assert_eq!(local_endpoint_port("http://127.0.0.1/v1"), Some(80));
        assert_eq!(local_endpoint_port("https://example.com/v1"), None);
        assert_eq!(local_endpoint_port("http://192.168.1.10:8477/v1"), None);
        assert_eq!(local_endpoint_port("not a url"), None);
    }

    #[test]
    fn download_progress_formats_fractions_and_bytes() {
        let download = DownloadState {
            downloaded: 512 * 1024 * 1024,
            total: 1024 * 1024 * 1024,
            file: String::new(),
        };
        assert!((download.fraction() - 0.5).abs() < 1e-6);
        assert_eq!(download.percent(), 50);
        assert!(download.detail().contains("50%"));
        assert_eq!(DownloadState::default().fraction(), 0.0);
    }

    #[test]
    fn priming_a_llama_model_does_not_deadlock() {
        let engine = Engine::new();
        if let Ok(mut shared) = engine.inner.lock() {
            shared.config = Some(EngineConfig {
                model: "ggml-org/cohere-transcribe-2.0-GGUF".to_string(),
                ..EngineConfig::default()
            });
        }
        let worker = engine.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = worker.prime_if_needed(
                "http://127.0.0.1:8477/v1",
                8477,
                Health {
                    model: "ggml-org/cohere-transcribe-2.0-GGUF".to_string(),
                    loaded: true,
                },
            );
            let _ = tx.send(result.is_ok());
        });
        let ok = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("prime_if_needed deadlocked");
        assert!(ok);
    }

    #[test]
    fn a_missing_interpreter_is_not_usable() {
        assert!(!interpreter_works(Path::new("/no/such/python")));
    }

    #[test]
    fn managed_endpoint_matches_the_shared_config_port() {
        let config = EngineConfig {
            port: 8477,
            ..EngineConfig::default()
        };
        let engine = Engine::new();
        assert!(engine.is_managed_with(&config, "http://127.0.0.1:8477/v1"));
        assert!(!engine.is_managed_with(&config, "http://127.0.0.1:9999/v1"));
        assert!(!engine.is_managed_with(&config, "https://api.example.com/v1"));

        engine.set_local_managed(false);
        assert!(!engine.is_managed_with(&config, "http://127.0.0.1:8477/v1"));
    }
}
