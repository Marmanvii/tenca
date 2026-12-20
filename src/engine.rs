//! Local transcription engine, shared with the standalone STT Bridge app.
//!
//! Tenca reads and writes STT Bridge's own config and uses its supervisor, so
//! the config, Python venv, bridge.py and model cache are the same in both
//! apps. If a bridge is already answering on the configured port, Tenca uses
//! it without taking ownership; otherwise it starts one and stops it on exit.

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

pub use stt_bridge::config::ModelEntry as ModelInfo;

pub fn normalize_model(input: &str) -> String {
    config::normalize_model(input)
}

/// A registry entry whose backend is llama.cpp rather than the bridge.
fn llama_entry(model: &str) -> Option<ModelInfo> {
    Engine::registry()
        .into_iter()
        .find(|entry| entry.id == model && entry.backend == "llama.cpp")
}

pub fn is_llama_model(model: &str) -> bool {
    llama_entry(model).is_some()
}

fn llama_files(model: &str) -> Option<Vec<String>> {
    llama_entry(model).map(|entry| entry.files).filter(|files| !files.is_empty())
}

fn llama_root() -> PathBuf {
    config::data_dir().join("llama")
}

fn llama_model_dir(model: &str) -> PathBuf {
    llama_root().join("models").join(model.replace('/', "__"))
}

fn llama_log() -> PathBuf {
    config::data_dir().join("llama.log")
}

fn download_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(None)
        .build()
        .into()
}

fn no_window(command: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

#[derive(Clone, Copy)]
struct LlamaVariant {
    name: &'static str,
    asset: &'static str,
    cudart: Option<&'static str>,
    gpu: bool,
}

fn cpu_variant() -> LlamaVariant {
    LlamaVariant {
        name: "cpu",
        asset: "llama-{build}-bin-win-cpu-x64.zip",
        cudart: None,
        gpu: false,
    }
}

fn cuda_135_variant() -> LlamaVariant {
    LlamaVariant {
        name: "cuda-13.5",
        asset: "llama-{build}-bin-win-cuda-13.5-x64.zip",
        cudart: Some("cudart-llama-bin-win-cuda-13.5-x64.zip"),
        gpu: true,
    }
}

fn cuda_124_variant() -> LlamaVariant {
    LlamaVariant {
        name: "cuda-12.4",
        asset: "llama-{build}-bin-win-cuda-12.4-x64.zip",
        cudart: Some("cudart-llama-bin-win-cuda-12.4-x64.zip"),
        gpu: true,
    }
}

/// NVIDIA driver major version from `nvidia-smi`, when an NVIDIA GPU exists.
fn nvidia_driver() -> Option<u32> {
    let mut command = Command::new("nvidia-smi");
    command.args([
        "--query-gpu=driver_version",
        "--format=csv,noheader",
    ]);
    let output = no_window(&mut command).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.lines().next()?.trim();
    version.split('.').next()?.parse().ok()
}

/// CUDA 13 builds need driver 580 or newer; CUDA 12.4 needs 551 or newer.
fn llama_variant() -> LlamaVariant {
    match std::env::var("TENCA_LLAMA_VARIANT").ok().as_deref() {
        Some("cpu") => return cpu_variant(),
        Some("cuda-13.5") => return cuda_135_variant(),
        Some("cuda-12.4") => return cuda_124_variant(),
        _ => {}
    }
    match nvidia_driver() {
        Some(major) if major >= 580 => cuda_135_variant(),
        Some(major) if major >= 551 => cuda_124_variant(),
        _ => cpu_variant(),
    }
}

fn unpack_archive(url: &str, dest: &Path, name: &str) -> Result<()> {
    let archive = dest.join(name);
    let response = download_agent()
        .get(url)
        .call()
        .map_err(|_| anyhow!("Couldn't download llama.cpp from {url}. Check your internet connection."))?;
    let mut reader = response.into_body().into_reader();
    let mut file = File::create(&archive).context("Couldn't save the llama.cpp archive.")?;
    std::io::copy(&mut reader, &mut file).context("Couldn't save the llama.cpp archive.")?;
    drop(file);
    let script = format!(
        "Expand-Archive -Force -Path '{}' -DestinationPath '{}'",
        archive.display(),
        dest.display()
    );
    let mut command = Command::new("powershell");
    command.args(["-NoProfile", "-Command", &script]);
    let status = no_window(&mut command)
        .status()
        .context("Couldn't unpack llama.cpp.")?;
    let _ = std::fs::remove_file(&archive);
    anyhow::ensure!(status.success(), "Couldn't unpack llama.cpp.");
    Ok(())
}

fn spawn_llama(
    server: &Path,
    main: &Path,
    mmproj: Option<&Path>,
    port: u16,
    model: &str,
    gpu: bool,
) -> Result<Child> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(llama_log())
        .context("Couldn't open the llama.cpp log.")?;
    let mut command = Command::new(server);
    command.arg("-m").arg(main);
    if let Some(mmproj) = mmproj {
        command.arg("--mmproj").arg(mmproj);
    }
    command.args(["--host", "127.0.0.1", "--port"]);
    command.arg(port.to_string());
    command.args(["--alias", model]);
    if gpu {
        command.args(["-ngl", "99"]);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log.try_clone()?))
        .stderr(Stdio::from(log));
    no_window(&mut command)
        .spawn()
        .context("Couldn't start llama-server.")
}

/// Downloads and unpacks llama-server for one variant when it is not there yet.
fn ensure_llama_server(variant: LlamaVariant) -> Result<PathBuf> {
    let dir = llama_root().join(format!("bin-{}", variant.name));
    let server = dir.join("llama-server.exe");
    if server.is_file() {
        return Ok(server);
    }
    std::fs::create_dir_all(&dir).context("Couldn't create the llama.cpp folder.")?;
    let base = format!(
        "https://github.com/ggml-org/llama.cpp/releases/download/{build}/",
        build = LLAMA_BUILD
    );
    unpack_archive(
        &format!("{base}{}", variant.asset.replace("{build}", LLAMA_BUILD)),
        &dir,
        "llama.zip",
    )?;
    if let Some(cudart) = variant.cudart {
        unpack_archive(&format!("{base}{cudart}"), &dir, "cudart.zip")
            .context("llama.cpp needs the CUDA runtime files")?;
    }
    anyhow::ensure!(
        server.is_file(),
        "The llama.cpp archive doesn't contain llama-server.exe."
    );
    Ok(server)
}

fn download_llama_files(engine: &Engine, model: &str, files: &[String]) -> Result<()> {
    let dir = llama_model_dir(model);
    std::fs::create_dir_all(&dir).context("Couldn't create the model folder.")?;
    for file in files {
        let dest = dir.join(file);
        if dest.metadata().map(|meta| meta.len() > 1_000_000).unwrap_or(false) {
            continue;
        }
        let url = format!("https://huggingface.co/{model}/resolve/main/{file}");
        let response = download_agent()
            .get(&url)
            .call()
            .map_err(|_| anyhow!("Couldn't download {file}. Check your internet connection."))?;
        let total = response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let mut reader = response.into_body().into_reader();
        let partial = dest.with_extension("part");
        let mut out = File::create(&partial).context("Couldn't write the model file.")?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut downloaded = 0u64;
        loop {
            let read = reader.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            out.write_all(&buffer[..read])?;
            downloaded += read as u64;
            if let Ok(mut shared) = engine.inner.lock() {
                shared.downloads.insert(
                    model.to_string(),
                    DownloadState {
                        downloaded,
                        total,
                        file: file.clone(),
                    },
                );
            }
        }
        out.flush()?;
        drop(out);
        std::fs::rename(&partial, &dest)?;
    }
    Ok(())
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

/// llama.cpp release used for GGUF models. It must include the Cohere
/// Transcribe 2.0 support merged in pull request 34034.
const LLAMA_BUILD: &str = "b13358";

struct LlamaProcess {
    child: Child,
    model: String,
}

#[derive(Default)]
struct Shared {
    supervisor: Option<Supervisor>,
    llama: Option<LlamaProcess>,
    lock: Option<File>,
    config: Option<EngineConfig>,
    owned_model: Option<String>,
    /// Shown instead of the supervisor phase while Tenca loads the model.
    custom_phase: Option<String>,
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

impl Engine {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Shared {
                config: Some(EngineConfig::load()),
                ..Default::default()
            })),
            local_managed: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Whether Tenca may start and own the local engine. Disabled when the
    /// user picks an external compatible endpoint, even if its URL is loopback.
    pub fn set_local_managed(&self, managed: bool) {
        self.local_managed.store(managed, Ordering::Relaxed);
    }

    pub fn local_endpoint(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.shared_config().port)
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

    /// Re-reads the shared STT Bridge config so edits made by the standalone
    /// app are seen before starting a meeting.
    pub fn reload_config(&self) -> EngineConfig {
        let config = EngineConfig::load();
        if let Ok(mut shared) = self.inner.lock() {
            shared.config = Some(config.clone());
        }
        config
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
        self.local_managed.load(Ordering::Relaxed)
            && local_endpoint_port(base) == Some(config.port)
    }

    fn owns_engine(&self) -> bool {
        self.inner
            .lock()
            .map(|shared| shared.supervisor.is_some() || shared.llama.is_some())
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
        let managed =
            self.local_managed.load(Ordering::Relaxed) && endpoint_port == Some(config.port);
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

        if let Some(llama) = &shared.llama {
            let health = shared.last_health.clone();
            out.owned = true;
            out.running = health.is_some();
            out.loaded = out.running;
            out.model = llama.model.clone();
            out.phase = if out.running {
                "Running: model in memory".to_string()
            } else {
                shared
                    .custom_phase
                    .clone()
                    .unwrap_or_else(|| "Starting llama.cpp…".to_string())
            };
            out.state = if out.error.is_some() {
                EngineState::Error
            } else if out.running {
                EngineState::Running
            } else {
                EngineState::Starting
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
                "Running: model in memory".to_string()
            } else {
                "Running: weights released".to_string()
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
            return self.fail("Choose a model or type a model ID first.".to_string());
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
            .map_err(|err| anyhow!("Couldn't save the STT Bridge settings: {err}."))?;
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

    pub fn downloads(&self) -> HashMap<String, DownloadState> {
        self.inner
            .lock()
            .map(|shared| shared.downloads.clone())
            .unwrap_or_default()
    }

    pub fn model_download(&self, model: &str) -> Option<DownloadState> {
        self.inner
            .lock()
            .ok()
            .and_then(|shared| shared.downloads.get(model).cloned())
    }

    pub fn take_model_download_result(&self, model: &str) -> Option<Result<(), String>> {
        self.inner
            .lock()
            .ok()
            .and_then(|mut shared| shared.download_results.remove(model))
    }

    /// Downloads one model from the Settings list without changing which model
    /// the engine runs.
    pub fn start_model_download(&self, input: &str) -> Result<()> {
        let model = config::normalize_model(input);
        if let Some(files) = llama_files(&model) {
            if model_is_cached(&model) {
                return Err(anyhow!("{model} is already downloaded"));
            }
            {
                let shared = self
                    .inner
                    .lock()
                    .map_err(|_| anyhow!("The local engine is busy. Wait a moment and try again."))?;
                if shared.downloads.contains_key(&model) {
                    return Err(anyhow!("{model} is already downloading"));
                }
            }
            if let Ok(mut shared) = self.inner.lock() {
                shared.error = None;
                shared.download_results.remove(&model);
                shared
                    .downloads
                    .insert(model.clone(), DownloadState::default());
            }
            let engine = self.clone();
            let worker_model = model.clone();
            std::thread::spawn(move || {
                let result = download_llama_files(&engine, &worker_model, &files);
                if result.is_ok() {
                    let data = config::data_dir();
                    append_line(&data.join("models-ready.txt"), &worker_model);
                    append_line(&data.join("models-used.txt"), &worker_model);
                }
                if let Ok(mut shared) = engine.inner.lock() {
                    shared.downloads.remove(&worker_model);
                    shared
                        .download_results
                        .insert(worker_model, result.map_err(|err| format!("{err}")));
                }
            });
            return Ok(());
        }
        if stt_bridge::uninstall::model_dir(&model).is_none() {
            return Err(anyhow!(
                "{model:?} isn't a Hugging Face model ID Tenca can download. Use a repo ID like org/model."
            ));
        }
        if model_is_cached(&model) {
            return Err(anyhow!("{model} is already downloaded"));
        }
        {
            let shared = self
                .inner
                .lock()
                .map_err(|_| anyhow!("The local engine is busy. Wait a moment and try again."))?;
            if shared.downloads.contains_key(&model) {
                return Err(anyhow!("{model} is already downloading"));
            }
        }
        let script = stt_bridge::supervisor::downloader_script()
            .map_err(|_| anyhow!("Tenca couldn't prepare the model downloader. Check that the STT Bridge folder is writable."))?;
        let dir = config::data_dir();
        let progress_path = dir.join(format!(
            "download-progress-row-{:016x}.json",
            stable_hash(&model)
        ));
        if let Ok(mut shared) = self.inner.lock() {
            shared.error = None;
            shared.download_results.remove(&model);
            shared.downloads.insert(model.clone(), DownloadState::default());
        }
        let engine = self.clone();
        let worker_model = model.clone();
        std::thread::spawn(move || {
            let python = {
                let _guard = ENV_SETUP.lock().unwrap_or_else(|err| err.into_inner());
                ensure_download_python(&config::data_dir())
            };
            let result = python.and_then(|python| {
                run_row_download(
                    &engine,
                    &python,
                    &script,
                    &worker_model,
                    &progress_path,
                )
            });
            let _ = std::fs::remove_file(&progress_path);
            let _ = std::fs::remove_file(progress_path.with_extension("tmp"));
            if result.is_ok() {
                let data = config::data_dir();
                append_line(&data.join("models-ready.txt"), &worker_model);
                append_line(&data.join("models-used.txt"), &worker_model);
            }
            if let Ok(mut shared) = engine.inner.lock() {
                shared.downloads.remove(&worker_model);
                shared
                    .download_results
                    .insert(worker_model, result.map_err(|err| format!("{err}")));
            }
        });
        Ok(())
    }

    /// Removes one model's cached checkpoint, keeping blobs shared with other
    /// cached repos. Refuses while that model is loaded or downloading.
    pub fn delete_model(&self, input: &str) -> Result<u64> {
        let model = config::normalize_model(input);
        if llama_files(&model).is_some() {
            {
                let shared = self
                    .inner
                    .lock()
                    .map_err(|_| anyhow!("The local engine is busy. Wait a moment and try again."))?;
                if shared.downloads.contains_key(&model) {
                    return Err(anyhow!(
                        "Wait for the download to finish before deleting {model}."
                    ));
                }
                if let Some(llama) = &shared.llama {
                    if llama.model == model {
                        return Err(anyhow!(
                            "Stop the local engine before deleting the model it is using."
                        ));
                    }
                }
            }
            let dir = llama_model_dir(&model);
            let mut freed = 0u64;
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    if let Ok(meta) = entry.metadata() {
                        freed += meta.len();
                    }
                }
            }
            if dir.exists() {
                std::fs::remove_dir_all(&dir).map_err(|err| {
                    anyhow!(
                        "Couldn't delete the cached model at {}: {}.",
                        dir.display(),
                        errors::io_problem(&err)
                    )
                })?;
            }
            let data = config::data_dir();
            remove_line(&data.join("models-ready.txt"), &model);
            remove_line(&data.join("models-used.txt"), &model);
            return Ok(freed);
        }
        if stt_bridge::uninstall::model_dir(&model).is_none() {
            return Err(anyhow!(
                "{model:?} isn't in Tenca's Hugging Face cache."
            ));
        }
        {
            let shared = self
                .inner
                .lock()
                .map_err(|_| anyhow!("The local engine is busy. Wait a moment and try again."))?;
            if shared.downloads.contains_key(&model) {
                return Err(anyhow!(
                    "Wait for the download to finish before deleting {model}."
                ));
            }
            if let Some(supervisor) = &shared.supervisor {
                let status = supervisor.status();
                if shared.owned_model.as_deref() == Some(model.as_str())
                    && status.phase != "Stopped"
                {
                    return Err(anyhow!(
                        "Stop the local engine before deleting the model it is using."
                    ));
                }
            }
        }
        if !self.owns_engine() {
            let port = self.shared_config().port;
            if let Some(health) = probe_health(port) {
                if health.model == model {
                    return Err(anyhow!(
                        "Stop the local engine before deleting the model it is using."
                    ));
                }
            }
        }
        let cached = stt_bridge::uninstall::cached_models(std::slice::from_ref(&model));
        let mut freed = 0u64;
        for entry in &cached {
            freed += entry.size;
            std::fs::remove_dir_all(&entry.dir).map_err(|err| {
                anyhow!(
                    "Couldn't delete the cached model at {}: {}.",
                    entry.dir.display(),
                    errors::io_problem(&err)
                )
            })?;
            for blob in &entry.exclusive_blobs {
                let _ = std::fs::remove_file(blob);
            }
        }
        let data = config::data_dir();
        remove_line(&data.join("models-ready.txt"), &model);
        remove_line(&data.join("models-used.txt"), &model);
        Ok(freed)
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
        std::fs::create_dir_all(&dir).context("Couldn't create the STT Bridge data folder.")?;
        let path = dir.join("engine.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|err| {
                anyhow!(
                    "Couldn't open the engine lock file at {}: {}.",
                    path.display(),
                    errors::io_problem(&err)
                )
            })?;        if file.try_lock().is_err() {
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

    fn start_llama(&self, config: EngineConfig) -> Result<()> {
        let model = config.model.clone();
        let files = llama_files(&model)
            .ok_or_else(|| anyhow!("{model} doesn't have downloadable llama.cpp files in the registry."))?;
        let dir = llama_model_dir(&model);
        let main = dir.join(&files[0]);
        anyhow::ensure!(
            main.is_file(),
            "{model} is not downloaded yet. Use Download in Settings first."
        );
        let mmproj = files.get(1).map(|file| dir.join(file));

        let variant = llama_variant();
        let server = ensure_llama_server(variant)?;
        let mut child = spawn_llama(&server, &main, mmproj.as_deref(), config.port, &model, variant.gpu)?;

        if variant.gpu {
            // A CUDA build can fail right away when the driver or the runtime
            // DLLs are missing; give it a moment and retry on the CPU build.
            std::thread::sleep(Duration::from_millis(2500));
            if let Ok(Some(status)) = child.try_wait() {
                eprintln!(
                    "llama.cpp {} exited early ({status}); falling back to cpu",
                    variant.name
                );
                let cpu = cpu_variant();
                let server = ensure_llama_server(cpu)?;
                child = spawn_llama(&server, &main, mmproj.as_deref(), config.port, &model, false)?;
            }
        }

        if let Ok(mut shared) = self.inner.lock() {
            shared.error = None;
            shared.custom_phase = None;
            shared.owned_model = Some(model.clone());
            shared.last_health = None;
            shared.llama = Some(LlamaProcess { child, model });
        }
        Ok(())
    }

    fn start_owned(&self, config: EngineConfig) -> Result<()> {
        if is_llama_model(&config.model) {
            return self.start_llama(config);
        }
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
        let llama = self
            .inner
            .lock()
            .ok()
            .and_then(|mut shared| shared.llama.take());
        if let Some(mut process) = llama {
            let _ = process.child.kill();
            let _ = process.child.wait();
            if let Ok(mut shared) = self.inner.lock() {
                shared.owned_model = None;
                shared.last_health = None;
                shared.custom_phase = None;
                shared.lock = None;
            }
        }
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
                    let message = format!("Couldn't start the local engine: {error}");
                    return self.fail_owned(message);
                }
            }
            let llama_exit = self.inner.lock().ok().and_then(|mut shared| {
                shared
                    .llama
                    .as_mut()
                    .and_then(|llama| llama.child.try_wait().ok().flatten())
            });
            if let Some(status) = llama_exit {
                let message = format!(
                    "llama.cpp exited ({status}). See the log at {}.",
                    llama_log().display()
                );
                return self.fail_owned(message);
            }
            if let Some(health) = probe_health(port) {
                if let Ok(mut shared) = self.inner.lock() {
                    shared.last_health = Some(health.clone());
                }
                return Ok(health);
            }
            if started.elapsed() > START_TIMEOUT {
                let log = if self
                    .inner
                    .lock()
                    .map(|shared| shared.llama.is_some())
                    .unwrap_or(false)
                {
                    llama_log()
                } else {
                    config::data_dir().join("bridge.log")
                };
                let message =
                    format!("The local engine didn't start in time. See the log at {}.", log.display());
                return self.fail_owned(message);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn prime_if_needed(&self, base: &str, port: u16, health: Health) -> Result<()> {
        let configured_model = self.shared_config().model;
        if is_llama_model(&configured_model) {
            // llama-server loads the model before it answers /health.
            if let Ok(mut shared) = self.inner.lock() {
                shared.last_health = Some(Health {
                    model: configured_model,
                    loaded: true,
                });
            }
            return Ok(());
        }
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
                    "The local engine is running, but the speech model couldn't be loaded: {err}"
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

/// The shared STT Bridge virtualenv may not exist until the local engine has
/// been started once. Model downloads need only huggingface_hub and tqdm, so
/// create the venv and install those packages here; the engine setup later
/// adds the rest of its dependencies to the same venv.
fn ensure_download_python(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).context("Couldn't create the STT Bridge data folder.")?;
    let python = stt_bridge::supervisor::venv_python();
    let venv = dir.join("venv");
    if venv.exists() && !interpreter_works(&python) {
        std::fs::remove_dir_all(&venv)
            .context("Couldn't replace the local engine environment.")?;
    }
    if python.exists() && download_deps_ready(&python) {
        return Ok(python);
    }

    let uv = find_executable("uv", &["/opt/homebrew/bin/uv", "/usr/local/bin/uv"]);
    if !python.exists() {
        let mut uv_error = None;
        if let Some(uv) = &uv {
            match uv_python(uv) {
                Some(base) => {
                    let mut command = Command::new(&base);
                    command.args(["-m", "venv", "--clear"]).arg(&venv);
                    match run_setup_command(command, "python -m venv") {
                        Ok(()) => {}
                        Err(err) => uv_error = Some(err),
                    }
                }
                None => uv_error = Some(anyhow!("Couldn't find Python 3.11 with uv.")),
            }
        }
        if !python.exists() {
            if let Some((python3, prefix)) = python_launcher() {
                let mut command = Command::new(&python3);
                command.args(&prefix).args(["-m", "venv", "--clear"]).arg(&venv);
                run_setup_command(command, "python -m venv")
                    .context("Couldn't create the local engine environment.")?;
            } else {
                return match uv_error {
                    Some(err) => Err(err.context("Couldn't create the local engine environment.")),
                    None => Err(anyhow!(
                        "Install uv or Python 3 to set up the local engine environment."
                    )),
                };
            }
        }
    }
    if !python.exists() {
        return Err(anyhow!(
            "The local engine environment has no Python at {}.",
            python.display()
        ));
    }
    if !download_deps_ready(&python) {
        let installed = match &uv {
            Some(uv) => {
                let mut command = Command::new(uv);
                command
                    .args(["pip", "install", "--quiet", "--python"])
                    .arg(&python)
                    .args(["huggingface_hub", "tqdm"]);
                run_setup_command(command, "uv pip install").is_ok()
            }
            None => false,
        };
        if !installed {
            let mut command = Command::new(&python);
            command
                .args(["-m", "pip", "install", "--quiet", "huggingface_hub", "tqdm"]);
            run_setup_command(command, "pip install")
                .context("Couldn't install the model downloader packages.")?;
        }
    }
    if !download_deps_ready(&python) {
        return Err(anyhow!(
            "The local engine environment is missing huggingface_hub or tqdm."
        ));
    }
    Ok(python)
}

/// Programs shipped beside the app: `uv.exe` in the Windows zip, `uv` in the
/// Linux tarball and AppImage.
fn bundled_program(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let file = if cfg!(target_os = "windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    for folder in [dir.to_path_buf(), dir.join("tools"), dir.join("bin")] {
        let candidate = folder.join(&file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn runs(program: &Path, prefix: &[&str]) -> bool {
    Command::new(program)
        .args(prefix)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// A Python 3 launcher and its leading arguments. Windows often has `py` or
/// `python` rather than `python3`.
fn python_launcher() -> Option<(PathBuf, Vec<&'static str>)> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "windows") {
        &[("python3", &[]), ("python", &[]), ("py", &["-3"])]
    } else {
        &[("python3", &[]), ("python", &[])]
    };
    for (name, prefix) in candidates {
        if runs(Path::new(name), prefix) {
            return Some((PathBuf::from(name), prefix.to_vec()));
        }
    }
    for extra in ["/usr/bin/python3", "/opt/homebrew/bin/python3", "/usr/local/bin/python3"] {
        if Path::new(extra).is_file() {
            return Some((PathBuf::from(extra), Vec::new()));
        }
    }
    None
}

fn find_executable(name: &str, extra: &[&str]) -> Option<PathBuf> {
    if let Some(found) = bundled_program(name) {
        return Some(found);
    }
    let found = Command::new(name)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if found {
        return Some(PathBuf::from(name));
    }
    extra.iter().map(PathBuf::from).find(|path| path.is_file())
}

/// Whether a virtualenv interpreter actually starts.
fn interpreter_works(python: &Path) -> bool {
    Command::new(python)
        .args(["-c", "import sys"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Asks uv for a CPython 3.11 path, preferring the junction-resolved path.
fn query_uv_python(uv: &Path) -> Option<PathBuf> {
    for resolve in [true, false] {
        let mut command = Command::new(uv);
        command.args(["python", "find"]);
        if resolve {
            command.arg("--resolve-links");
        }
        command.arg("3.11");
        command.stdin(Stdio::null()).stderr(Stdio::null());
        let Ok(output) = command.output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(line) = text.lines().rev().find(|line| !line.trim().is_empty()) {
            let path = PathBuf::from(line.trim());
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Uses uv to obtain CPython 3.11, then lets CPython create the venv.
/// `uv venv` writes a Windows trampoline that can fail to follow uv's
/// managed-Python junction and then cannot launch at all.
fn uv_python(uv: &Path) -> Option<PathBuf> {
    if let Some(path) = query_uv_python(uv) {
        return Some(path);
    }
    let mut command = Command::new(uv);
    command.args(["python", "install", "3.11"]);
    let _ = run_setup_command(command, "uv python install");
    query_uv_python(uv)
}

fn download_deps_ready(python: &Path) -> bool {
    Command::new(python)
        .args(["-c", "import huggingface_hub, tqdm"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn run_setup_command(mut command: Command, what: &str) -> Result<()> {
    command.stdin(Stdio::null());
    let output = command
        .output()
        .with_context(|| format!("Couldn't start {what}."))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail: String = stderr
            .trim()
            .lines()
            .last()
            .unwrap_or("")
            .chars()
            .take(300)
            .collect();
        return Err(anyhow!("Local engine setup failed while running {what}: {detail}"));
    }
    Ok(())
}

fn run_row_download(
    engine: &Engine,
    python: &Path,
    script: &Path,
    model: &str,
    progress_path: &Path,
) -> Result<()> {
    let _ = std::fs::remove_file(progress_path);
    let mut child = Command::new(python)
        .arg(script)
        .arg(model)
        .arg(progress_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Tenca couldn't start the model downloader.")?;
    loop {
        if let Ok(text) = std::fs::read_to_string(progress_path) {
            if let Ok(download) =
                serde_json::from_str::<stt_bridge::supervisor::DownloadProgress>(&text)
            {
                if let Ok(mut shared) = engine.inner.lock() {
                    shared.downloads.insert(
                        model.to_string(),
                        DownloadState {
                            downloaded: download.downloaded,
                            total: download.total,
                            file: download.file,
                        },
                    );
                }
            }
        }
        match child.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => {
                eprintln!("download: {model} exited with {status}");
                return Err(anyhow!(
                    "The download stopped before finishing. Check your internet connection and try again."
                ));
            }
            None => std::thread::sleep(Duration::from_millis(150)),
        }
    }
}

fn stable_hash(value: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Whether each model has a complete checkpoint in the shared Hugging Face
/// cache. Used by the Settings list to enable Download or Delete.
pub fn cached_model_ids(models: &[String]) -> HashMap<String, bool> {
    models
        .iter()
        .map(|model| (model.clone(), model_is_cached(model)))
        .collect()
}

pub fn model_is_cached(model: &str) -> bool {
    if let Some(files) = llama_files(model) {
        let dir = llama_model_dir(model);
        return files.iter().all(|file| {
            dir.join(file)
                .metadata()
                .map(|meta| meta.len() > 1_000_000)
                .unwrap_or(false)
        });
    }
    let Some(dir) = stt_bridge::uninstall::model_dir(model) else {
        return false;
    };
    if !dir.is_dir() {
        return false;
    }
    let mut seen = HashSet::new();
    let mut size = 0u64;
    let mut broken = false;
    scan_cache(&dir, &mut seen, &mut size, &mut broken);
    !broken && size > 1_000_000
}

fn scan_cache(path: &Path, seen: &mut HashSet<PathBuf>, size: &mut u64, broken: &mut bool) {
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        if entry.file_name().to_string_lossy().ends_with(".incomplete") {
            *broken = true;
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            match std::fs::canonicalize(&child) {
                Ok(target) => {
                    if seen.insert(target.clone()) {
                        if let Ok(meta) = std::fs::metadata(&target) {
                            *size += meta.len();
                        }
                    }
                }
                Err(_) => *broken = true,
            }
        } else if kind.is_dir() {
            scan_cache(&child, seen, size, broken);
        } else if seen.insert(child) {
            if let Ok(meta) = entry.metadata() {
                *size += meta.len();
            }
        }
    }
}

fn append_line(path: &Path, value: &str) {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    if existing.lines().any(|line| line == value) {
        return;
    }
    let mut text = existing;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(value);
    text.push('\n');
    let _ = std::fs::write(path, text);
}

fn remove_line(path: &Path, value: &str) {
    let Ok(existing) = std::fs::read_to_string(path) else {
        return;
    };
    let kept: Vec<&str> = existing.lines().filter(|line| *line != value).collect();
    let mut text = kept.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    let _ = std::fs::write(path, text);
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
