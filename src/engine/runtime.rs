use super::*;
use crate::tr;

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

pub(super) fn probe_health(port: u16) -> Option<Health> {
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

pub(super) fn prime_model(base: &str) -> Result<()> {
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

impl Engine {
    pub(super) fn start_owned(&self, config: EngineConfig) -> Result<()> {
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

    pub(super) fn stop_owned(&self) {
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

    pub(super) fn fail_owned<T>(&self, message: String) -> Result<T> {
        self.stop_owned();
        self.fail(message)
    }

    pub(super) fn wait_ready(&self, port: u16) -> Result<Health> {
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
                    let message = tr!(
                        "Couldn't start the local engine: {error}",
                        error = error
                    );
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
                let message = tr!(
                    "llama.cpp exited ({status}). See the log at {path}.",
                    status = status,
                    path = llama_log().display()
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
                let message = tr!(
                    "The local engine didn't start in time. See the log at {path}.",
                    path = log.display()
                );
                return self.fail_owned(message);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    pub(super) fn prime_if_needed(&self, base: &str, port: u16, health: Health) -> Result<()> {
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
            shared.custom_phase = Some(tr!("Loading the speech model…"));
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
                let message = tr!(
                    "The local engine is running, but the speech model couldn't be loaded: {error}",
                    error = err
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
