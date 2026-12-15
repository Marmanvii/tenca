//! Local transcription engine, shared with the standalone STT Bridge app.
//!
//! Tenca reads and writes STT Bridge's own config and uses its supervisor, so
//! the config, Python venv, bridge.py and model cache are the same in both
//! apps. If a bridge is already answering on the configured port, Tenca uses
//! it without taking ownership; otherwise it starts one and stops it on exit.

use anyhow::{anyhow, Context, Result};
use std::fs::{File, OpenOptions};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use stt_bridge::config::{self, Config as EngineConfig};
use stt_bridge::supervisor::{Cmd, Supervisor};

pub use stt_bridge::config::ModelEntry as ModelInfo;

const HEALTH_CONNECT: Duration = Duration::from_millis(400);
const HEALTH_GLOBAL: Duration = Duration::from_millis(900);
/// Generous enough for a first launch that installs Python packages and
/// downloads a multi-gigabyte checkpoint.
const START_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// The first request may download the selected checkpoint and load it.
const PRIME_TIMEOUT: Duration = Duration::from_secs(45 * 60);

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
            return "Preparing download…".to_string();
        }
        let file = if self.file.is_empty() {
            String::new()
        } else {
            format!(" · {}", self.file)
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

#[derive(Default)]
struct Shared {
    supervisor: Option<Supervisor>,
    lock: Option<File>,
    config: Option<EngineConfig>,
    owned_model: Option<String>,
    /// Shown instead of the supervisor phase while Tenca loads the model.
    custom_phase: Option<String>,
    error: Option<String>,
    last_health: Option<Health>,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Mutex<Shared>>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Shared {
                config: Some(EngineConfig::load()),
                ..Default::default()
            })),
        }
    }

    pub fn data_dir() -> PathBuf {
        config::data_dir()
    }

    pub fn registry() -> Vec<ModelInfo> {
        config::registry()
    }

    pub fn configured_model(&self) -> String {
        self.shared_config().model
    }

    pub fn shared_config(&self) -> EngineConfig {
        self.inner
            .lock()
            .ok()
            .and_then(|shared| shared.config.clone())
            .unwrap_or_else(EngineConfig::load)
    }

    /// True when `base` points at the shared engine's loopback port.
    pub fn is_managed(&self, base: &str) -> bool {
        self.is_managed_with(&self.shared_config(), base)
    }

    fn is_managed_with(&self, config: &EngineConfig, base: &str) -> bool {
        local_endpoint_port(base) == Some(config.port)
    }

    fn owns_engine(&self) -> bool {
        self.inner
            .lock()
            .map(|shared| shared.supervisor.is_some())
            .unwrap_or(false)
    }

    /// Fast snapshot for the UI: no network or disk reads.
    pub fn status(&self, base: &str) -> EngineStatus {
        let shared = match self.inner.lock() {
            Ok(shared) => shared,
            Err(_) => return EngineStatus::default(),
        };
        let config = shared
            .config
            .clone()
            .unwrap_or_else(EngineConfig::default);
        let endpoint_port = local_endpoint_port(base);
        let local_endpoint = endpoint_port.is_some();
        let managed = endpoint_port == Some(config.port);
        let data_dir = config::data_dir();
        let mut out = EngineStatus {
            managed,
            local_endpoint,
            endpoint_port,
            port: config.port,
            state: EngineState::Remote,
            running: false,
            owned: false,
            loaded: false,
            model: config.model.clone(),
            configured_model: config.model.clone(),
            phase: String::new(),
            error: shared.error.clone(),
            download: None,
            data_dir,
        };
        if !managed {
            out.phase = if local_endpoint {
                format!("STT Bridge uses port {}", config.port)
            } else {
                "Remote endpoint".to_string()
            };
            return out;
        }

        if let Some(supervisor) = &shared.supervisor {
            let sup = supervisor.status();
            out.owned = true;
            out.error = shared.error.clone().or(sup.error);
            out.phase = match &shared.custom_phase {
                Some(phase) => phase.clone(),
                None => match sup.phase.as_str() {
                    "Starting…" => "Starting local engine…".to_string(),
                    other => other.to_string(),
                },
            };
            let health = shared.last_health.clone();
            let sup_running = sup.phase.starts_with("Running");
            out.running = health.is_some() || sup_running;
            // Once the supervisor's own poll reaches Running it is authoritative
            // for loaded/weights-released; during startup and priming the last
            // health probe fills the gap.
            out.loaded = if sup_running {
                sup.loaded
            } else {
                health.as_ref().map(|h| h.loaded).unwrap_or(sup.loaded)
            };
            if let Some(health) = health.filter(|h| !h.model.is_empty()) {
                out.model = health.model;
            }
            out.download = sup.download.as_ref().map(|download| DownloadState {
                downloaded: download.downloaded,
                total: download.total,
                file: download.file.clone(),
            });
        } else if let Some(health) = shared.last_health.clone() {
            out.running = true;
            out.loaded = health.loaded;
            if !health.model.is_empty() {
                out.model = health.model;
            }
            out.phase = if health.loaded {
                "Running — model in memory".to_string()
            } else {
                "Running — weights released".to_string()
            };
        } else {
            out.phase = "Stopped".to_string();
        }

        if let Some(error) = &shared.error {
            out.error = Some(error.clone());
        }
        out.state = if out.error.is_some() {
            EngineState::Error
        } else if out.running {
            EngineState::Running
        } else if out.owned {
            EngineState::Starting
        } else {
            EngineState::Stopped
        };
        out
    }

    /// Probes the local engine's `/health` and returns a fresh status.
    ///
    /// When Tenca owns the supervisor its worker already polls `/health` every
    /// 1.5 s, so only adopted or stopped engines are probed from here.
    pub fn refresh(&self, base: &str) -> EngineStatus {
        let probe_port = {
            let shared = match self.inner.lock() {
                Ok(shared) => shared,
                Err(_) => return EngineStatus::default(),
            };
            if shared.supervisor.is_some() {
                None
            } else {
                let config = shared
                    .config
                    .clone()
                    .unwrap_or_else(EngineConfig::default);
                self.is_managed_with(&config, base)
                    .then_some(config.port)
            }
        };
        if let Some(port) = probe_port {
            let health = probe_health(port);
            if let Ok(mut shared) = self.inner.lock() {
                shared.last_health = health;
            }
        }
        self.status(base)
    }

    /// Makes sure the local engine is running and the model is loaded.
    ///
    /// Does nothing for remote endpoints or loopback endpoints on another
    /// port. Safe to call in a background thread; progress is visible through
    /// `status()`.
    pub fn ensure(&self, base: &str) -> Result<()> {
        let config = EngineConfig::load();
        if let Ok(mut shared) = self.inner.lock() {
            shared.config = Some(config.clone());
        }
        if !self.is_managed_with(&config, base) {
            return Ok(());
        }
        if let Err(message) = config.validate() {
            return self.fail(format!("STT Bridge config is invalid: {message}"));
        }
        let port = config.port;

        if let Ok(mut shared) = self.inner.lock() {
            shared.error = None;
        }

        let owned = self.owns_engine();
        let health = probe_health(port);

        if owned {
            let needs_restart = self
                .inner
                .lock()
                .ok()
                .and_then(|shared| shared.owned_model.clone())
                .as_deref()
                != Some(config.model.as_str());
            if needs_restart {
                self.stop_owned();
                self.acquire_lock()?;
                self.start_owned(config.clone())?;
            }
        } else if health.is_some() {
            // Someone else (usually the STT Bridge app) already runs it.
            if let Ok(mut shared) = self.inner.lock() {
                shared.last_health = health.clone();
            }
        } else {
            self.acquire_lock()?;
            // Another owner may have started it while we waited for the lock.
            if let Some(health) = probe_health(port) {
                self.release_lock();
                if let Ok(mut shared) = self.inner.lock() {
                    shared.last_health = Some(health);
                }
            } else {
                self.start_owned(config.clone())?;
            }
        }

        let health = self.wait_ready(port)?;
        self.prime_if_needed(base, port, health)
    }

    /// Saves a new model to the shared STT Bridge config and restarts or
    /// starts the local engine, then loads the model.
    pub fn apply_model(&self, base: &str, model: &str) -> Result<()> {
        let model = config::normalize_model(model);
        if model.is_empty() {
            return self.fail("Model is required.".to_string());
        }
        let current = self.shared_config();
        if !self.is_managed_with(&current, base) {
            return Err(anyhow!(
                "Set the endpoint to http://127.0.0.1:{}/v1 to use the local engine.",
                current.port
            ));
        }
        if !self.owns_engine() && probe_health(current.port).is_some() {
            return Err(anyhow!(
                "The local engine is running from another app (for example STT Bridge). Change the model there or close it first."
            ));
        }
        let mut config = EngineConfig::load();
        config.model = model;
        if let Err(message) = config.validate() {
            return self.fail(format!("STT Bridge config is invalid: {message}"));
        }
        config
            .save()
            .context("could not save STT Bridge config")?;
        let port = config.port;
        if let Ok(mut shared) = self.inner.lock() {
            shared.config = Some(config.clone());
            shared.error = None;
        }
        if self.owns_engine() {
            self.stop_owned();
            self.acquire_lock()?;
            self.start_owned(config)?;
            let health = self.wait_ready(port)?;
            self.prime_if_needed(base, port, health)
        } else {
            self.ensure(base)
        }
    }

    /// Stops the engine if Tenca started it. An engine owned by STT Bridge is
    /// left running.
    pub fn shutdown(&self) {
        self.stop_owned();
        if let Ok(mut shared) = self.inner.lock() {
            shared.last_health = None;
            shared.custom_phase = None;
        }
    }

    fn fail<T>(&self, message: String) -> Result<T> {
        if let Ok(mut shared) = self.inner.lock() {
            shared.error = Some(message.clone());
        }
        Err(anyhow!(message))
    }

    fn acquire_lock(&self) -> Result<()> {
        let dir = config::data_dir();
        std::fs::create_dir_all(&dir).context("could not create the STT Bridge data directory")?;
        let path = dir.join("engine.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("could not open {}", path.display()))?;
        if file.try_lock().is_err() {
            // Another process is starting or owning the engine. Give it a
            // moment to answer, then use it if it comes up.
            let deadline = Instant::now() + Duration::from_secs(15);
            while Instant::now() < deadline {
                if let Ok(mut shared) = self.inner.lock() {
                    if let Some(config) = &shared.config {
                        if let Some(health) = probe_health(config.port) {
                            shared.last_health = Some(health);
                            return Ok(());
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            return self.fail(
                "Another app is starting the local engine. Wait a moment and press Start again."
                    .to_string(),
            );
        }
        if let Ok(mut shared) = self.inner.lock() {
            shared.lock = Some(file);
        }
        Ok(())
    }

    fn release_lock(&self) {
        if let Ok(mut shared) = self.inner.lock() {
            shared.lock = None;
        }
    }

    fn start_owned(&self, config: EngineConfig) -> Result<()> {
        if let Ok(mut shared) = self.inner.lock() {
            shared.error = None;
            shared.custom_phase = None;
            shared.owned_model = Some(config.model.clone());
            shared.last_health = None;
            if shared.supervisor.is_none() {
                shared.supervisor = Some(Supervisor::new());
            }
            if let Some(supervisor) = &shared.supervisor {
                supervisor.send(Cmd::Start(config));
            }
        }
        Ok(())
    }

    fn stop_owned(&self) {
        let supervisor = match self.inner.lock() {
            Ok(shared) => shared.supervisor.as_ref().map(|_| ()),
            Err(_) => None,
        };
        if supervisor.is_none() {
            self.release_lock();
            return;
        }
        // Ask the worker to stop the sidecar and wait until it has done so
        // before a new Start can observe the old process answering /health.
        if let Ok(shared) = self.inner.lock() {
            if let Some(supervisor) = &shared.supervisor {
                supervisor.send(Cmd::Stop);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let status = self
                .inner
                .lock()
                .ok()
                .and_then(|shared| shared.supervisor.as_ref().map(|sup| sup.status()));
            match status {
                Some(status) if !status.running || status.phase == "Stopped" => break,
                Some(_) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                _ => break,
            }
        }
        if let Ok(mut shared) = self.inner.lock() {
            if let Some(mut supervisor) = shared.supervisor.take() {
                supervisor.shutdown();
            }
            shared.lock = None;
            shared.owned_model = None;
            shared.last_health = None;
            shared.custom_phase = None;
        }
    }

    fn fail_owned<T>(&self, message: String) -> Result<T> {
        self.stop_owned();
        self.fail(message)
    }

    fn wait_ready(&self, port: u16) -> Result<Health> {
        let started = Instant::now();
        loop {
            let owned_status = self.inner.lock().ok().and_then(|shared| {
                shared
                    .supervisor
                    .as_ref()
                    .map(|supervisor| supervisor.status())
            });
            if let Some(status) = &owned_status {
                if let Some(error) = &status.error {
                    let message = format!("Could not start the local engine: {error}");
                    return self.fail_owned(message);
                }
            }
            if let Some(health) = probe_health(port) {
                if let Ok(mut shared) = self.inner.lock() {
                    shared.last_health = Some(health.clone());
                }
                return Ok(health);
            }
            if started.elapsed() > START_TIMEOUT {
                let message = format!(
                    "Timed out waiting for the local engine. See {}.",
                    config::data_dir().join("bridge.log").display()
                );
                return self.fail_owned(message);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn prime_if_needed(&self, base: &str, port: u16, health: Health) -> Result<()> {
        if health.loaded {
            return Ok(());
        }
        if let Ok(mut shared) = self.inner.lock() {
            shared.custom_phase = Some("Loading the speech model…".to_string());
        }
        let result = prime_model(base);
        match result {
            Ok(()) => {
                let health = probe_health(port).or_else(|| {
                    Some(Health {
                        model: self.shared_config().model,
                        loaded: true,
                    })
                });
                if let Ok(mut shared) = self.inner.lock() {
                    shared.custom_phase = None;
                    shared.last_health = health;
                }
                Ok(())
            }
            Err(err) => {
                if let Ok(mut shared) = self.inner.lock() {
                    shared.custom_phase = None;
                }
                let message = format!(
                    "The local engine is running, but the speech model could not be loaded: {err:#}"
                );
                if self.owns_engine() {
                    self.fail_owned(message)
                } else {
                    self.fail(message)
                }
            }
        }
    }
}

/// Port for loopback endpoints, `None` for remote or non-HTTP URLs.
pub fn local_endpoint_port(base: &str) -> Option<u16> {
    let rest = base.trim();
    let (rest, default_port) = if let Some(rest) = rest.strip_prefix("http://") {
        (rest, 80)
    } else {
        (rest.strip_prefix("https://")?, 443)
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        if host != "::1" {
            return None;
        }
        return match tail.strip_prefix(':') {
            Some(port) => port.parse().ok(),
            None => Some(default_port),
        };
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, default_port),
    };
    match host {
        "127.0.0.1" | "localhost" => Some(port),
        _ => None,
    }
}

fn probe_health(port: u16) -> Option<Health> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(HEALTH_GLOBAL))
        .timeout_connect(Some(HEALTH_CONNECT))
        .build()
        .into();
    let response = agent
        .get(&format!("http://127.0.0.1:{port}/health"))
        .call()
        .ok()?;
    let json: serde_json::Value = response.into_body().read_json().ok()?;
    if json["status"].as_str() != Some("ok") {
        return None;
    }
    Some(Health {
        model: json["model"].as_str().unwrap_or_default().to_string(),
        loaded: json["loaded"].as_bool().unwrap_or(false),
    })
}

fn prime_model(base: &str) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut out, spec)?;
        for _ in 0..16_000 {
            writer.write_sample(0i16)?;
        }
        writer.finalize()?;
    }
    crate::bridge::transcribe_with_timeout(&out.into_inner(), base, PRIME_TIMEOUT)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn managed_endpoint_matches_the_shared_config_port() {
        let config = EngineConfig {
            port: 8477,
            ..EngineConfig::default()
        };
        let engine = Engine::new();
        assert!(engine.is_managed_with(&config, "http://127.0.0.1:8477/v1"));
        assert!(!engine.is_managed_with(&config, "http://127.0.0.1:9999/v1"));
        assert!(!engine.is_managed_with(&config, "https://api.example.com/v1"));
    }
}
