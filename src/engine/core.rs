use super::*;
use crate::tr;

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

    pub(super) fn is_managed_with(&self, config: &EngineConfig, base: &str) -> bool {
        self.local_managed.load(Ordering::Relaxed)
            && local_endpoint_port(base) == Some(config.port)
    }

    pub(super) fn owns_engine(&self) -> bool {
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
                tr!("STT Bridge uses port {port}", port = config.port)
            } else {
                tr!("Remote endpoint")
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
                tr!("Running: model in memory")
            } else {
                shared
                    .custom_phase
                    .map(CustomPhase::label)
                    .unwrap_or_else(|| tr!("Starting llama.cpp…"))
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
            out.phase = match shared.custom_phase {
                Some(phase) => phase.label(),
                None => match sup.phase.as_str() {
                    "Starting…" => tr!("Starting local engine…"),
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
                tr!("Running: model in memory")
            } else {
                tr!("Running: weights released")
            };
        } else {
            out.phase = tr!("Stopped");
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
            return self.fail(tr!(
                "STT Bridge config is invalid: {message}",
                message = message
            ));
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
            return self.fail(tr!("Choose a model or type a model ID first."));
        }
        let current = self.shared_config();
        if !self.is_managed_with(&current, base) {
            return Err(anyhow!(
                "{}",
                tr!(
                    "Set the endpoint to http://127.0.0.1:{port}/v1 to use the local engine.",
                    port = current.port
                )
            ));
        }
        if !self.owns_engine() && probe_health(current.port).is_some() {
            return Err(anyhow!(
                "{}",
                tr!("The local engine is running from another app (for example STT Bridge). Change the model there or close it first.")
            ));
        }
        let mut config = EngineConfig::load();
        config.model = model;
        if let Err(message) = config.validate() {
            return self.fail(tr!(
                "STT Bridge config is invalid: {message}",
                message = message
            ));
        }
        config
            .save()
            .map_err(|err| {
                anyhow!(
                    "{}",
                    tr!(
                        "Couldn't save the STT Bridge settings: {error}.",
                        error = err
                    )
                )
            })?;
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

    /// Stops the engine if Tenca started it. An engine owned by STT Bridge is
    /// left running.
    pub fn shutdown(&self) {
        self.stop_owned();
        if let Ok(mut shared) = self.inner.lock() {
            shared.last_health = None;
            shared.custom_phase = None;
        }
    }

    pub(super) fn fail<T>(&self, message: String) -> Result<T> {
        if let Ok(mut shared) = self.inner.lock() {
            shared.error = Some(message.clone());
        }
        Err(anyhow!(message))
    }

    pub(super) fn acquire_lock(&self) -> Result<()> {
        let dir = config::data_dir();
        std::fs::create_dir_all(&dir)
            .context(tr!("Couldn't create the STT Bridge data folder."))?;
        let path = dir.join("engine.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|err| {
                anyhow!(
                    "{}",
                    tr!(
                        "Couldn't open the engine lock file at {path}: {reason}.",
                        path = path.display(),
                        reason = errors::io_problem(&err)
                    )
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
            return self.fail(tr!(
                "Another app is starting the local engine. Wait a moment and press Start again."
            ));
        }
        if let Ok(mut shared) = self.inner.lock() {
            shared.lock = Some(file);
        }
        Ok(())
    }

    pub(super) fn release_lock(&self) {
        if let Ok(mut shared) = self.inner.lock() {
            shared.lock = None;
        }
    }
}
