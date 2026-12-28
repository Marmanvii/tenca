use super::*;
use crate::tr;

impl Engine {
    /// Downloads one model from the Settings list without changing which model
    /// the engine runs.
    pub fn start_model_download(&self, input: &str) -> Result<()> {
        let model = config::normalize_model(input);
        if let Some(entry) = stt_bridge::tinyasr::entry(&model) {
            if model_is_cached(&model) {
                return Err(anyhow!(
                    "{}",
                    tr!("{model} is already downloaded", model = model)
                ));
            }
            {
                let shared = self.inner.lock().map_err(|_| {
                    anyhow!(
                        "{}",
                        tr!("The local engine is busy. Wait a moment and try again.")
                    )
                })?;
                if shared.downloads.contains_key(&model) {
                    return Err(anyhow!(
                        "{}",
                        tr!("{model} is already downloading", model = model)
                    ));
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
                let progress_engine = engine.clone();
                let progress_model = worker_model.clone();
                let result =
                    stt_bridge::tinyasr::download(&entry, move |downloaded, total, file| {
                        if let Ok(mut shared) = progress_engine.inner.lock() {
                            if let Some(state) = shared.downloads.get_mut(&progress_model) {
                                state.downloaded = downloaded;
                                state.total = total;
                                state.file = file.unwrap_or_default().to_string();
                            }
                        }
                    });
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
        if let Some(entry) = stt_bridge::rust_asr::entry(&model) {
            if model_is_cached(&model) {
                return Err(anyhow!(
                    "{}",
                    tr!("{model} is already downloaded", model = model)
                ));
            }
            {
                let shared = self.inner.lock().map_err(|_| {
                    anyhow!(
                        "{}",
                        tr!("The local engine is busy. Wait a moment and try again.")
                    )
                })?;
                if shared.downloads.contains_key(&model) {
                    return Err(anyhow!(
                        "{}",
                        tr!("{model} is already downloading", model = model)
                    ));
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
                let progress_engine = engine.clone();
                let progress_model = worker_model.clone();
                let result =
                    stt_bridge::rust_asr::download(&entry, move |downloaded, total, file| {
                        if let Ok(mut shared) = progress_engine.inner.lock() {
                            if let Some(state) = shared.downloads.get_mut(&progress_model) {
                                state.downloaded = downloaded;
                                state.total = total;
                                state.file = file.unwrap_or_default().to_string();
                            }
                        }
                    });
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
        Err(anyhow!(
            "{}",
            tr!(
                "{model} isn't a Hugging Face model ID Tenca can download. Use a repo ID like org/model.",
                model = format!("{model:?}")
            )
        ))
    }

    /// Removes one model's cached checkpoint. Refuses while that model is
    /// loaded or downloading.
    pub fn delete_model(&self, input: &str) -> Result<u64> {
        let model = config::normalize_model(input);
        if let Some(entry) = stt_bridge::tinyasr::entry(&model) {
            {
                let shared = self.inner.lock().map_err(|_| {
                    anyhow!(
                        "{}",
                        tr!("The local engine is busy. Wait a moment and try again.")
                    )
                })?;
                if shared.downloads.contains_key(&model) {
                    return Err(anyhow!(
                        "{}",
                        tr!(
                            "Wait for the download to finish before deleting {model}.",
                            model = model
                        )
                    ));
                }
                if let Some(supervisor) = &shared.supervisor {
                    let status = supervisor.status();
                    if shared.owned_model.as_deref() == Some(model.as_str())
                        && status.phase != "Stopped"
                    {
                        return Err(anyhow!(
                            "{}",
                            tr!("Stop the local engine before deleting the model it is using.")
                        ));
                    }
                }
            }
            if !self.owns_engine() {
                let port = self.shared_config().port;
                if let Some(health) = probe_health(port) {
                    if health.model == model {
                        return Err(anyhow!(
                            "{}",
                            tr!("Stop the local engine before deleting the model it is using.")
                        ));
                    }
                }
            }
            let freed = stt_bridge::tinyasr::remove(&entry).map_err(|err| {
                anyhow!(
                    "{}",
                    tr!(
                        "Couldn't delete the cached model at {path}: {reason}.",
                        path = stt_bridge::tinyasr::model_dir().display(),
                        reason = format!("{err}")
                    )
                )
            })?;
            let data = config::data_dir();
            remove_line(&data.join("models-ready.txt"), &model);
            remove_line(&data.join("models-used.txt"), &model);
            return Ok(freed);
        }
        if let Some(entry) = stt_bridge::rust_asr::entry(&model) {
            {
                let shared = self.inner.lock().map_err(|_| {
                    anyhow!(
                        "{}",
                        tr!("The local engine is busy. Wait a moment and try again.")
                    )
                })?;
                if shared.downloads.contains_key(&model) {
                    return Err(anyhow!(
                        "{}",
                        tr!(
                            "Wait for the download to finish before deleting {model}.",
                            model = model
                        )
                    ));
                }
                if let Some(supervisor) = &shared.supervisor {
                    let status = supervisor.status();
                    if shared.owned_model.as_deref() == Some(model.as_str())
                        && status.phase != "Stopped"
                    {
                        return Err(anyhow!(
                            "{}",
                            tr!("Stop the local engine before deleting the model it is using.")
                        ));
                    }
                }
            }
            if !self.owns_engine() {
                let port = self.shared_config().port;
                if let Some(health) = probe_health(port) {
                    if health.model == model {
                        return Err(anyhow!(
                            "{}",
                            tr!("Stop the local engine before deleting the model it is using.")
                        ));
                    }
                }
            }
            let freed = stt_bridge::rust_asr::remove(&entry).map_err(|err| {
                anyhow!(
                    "{}",
                    tr!(
                        "Couldn't delete the cached model at {path}: {reason}.",
                        path = stt_bridge::rust_asr::model_dir().display(),
                        reason = format!("{err}")
                    )
                )
            })?;
            let data = config::data_dir();
            remove_line(&data.join("models-ready.txt"), &model);
            remove_line(&data.join("models-used.txt"), &model);
            return Ok(freed);
        }
        Err(anyhow!(
            "{}",
            tr!(
                "{model} isn't in Tenca's Hugging Face cache.",
                model = format!("{model:?}")
            )
        ))
    }
}
