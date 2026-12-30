use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn local_mode(&self) -> bool {
        match self.config.engine_mode {
            Some(EngineMode::Local) => true,
            Some(EngineMode::External) => false,
            None => {
                tenca::engine::local_endpoint_port(&self.config.base_url)
                    == Some(self.engine.shared_config().port)
            }
        }
    }

    pub(crate) fn effective_base(&self) -> String {
        if self.local_mode() {
            self.engine.local_endpoint()
        } else {
            self.config.base_url.clone()
        }
    }

    pub(crate) fn set_transcription_mode(
        &mut self,
        mode: TranscriptionMode,
        cx: &mut Context<Self>,
    ) {
        if self.handle.is_some()
            || self.checking
            || self.engine_applying
            || self.finishing.is_some()
        {
            return;
        }
        if self.config.transcription_mode != mode {
            self.config.transcription_mode = mode;
            self.config.save();
            cx.notify();
        }
    }

    pub(crate) fn set_engine_mode(&mut self, mode: EngineMode, cx: &mut Context<Self>) {
        if self.checking || self.engine_applying || self.handle.is_some() {
            return;
        }
        self.config.engine_mode = Some(mode);
        self.config.save();
        let local = mode == EngineMode::Local;
        self.engine.set_local_managed(local);
        if !local {
            self.engine.shutdown();
        }
        self.engine_status = self.engine.status(&self.effective_base());
        self.notice = None;
        cx.notify();
    }

    pub(crate) fn set_remote_provider(
        &mut self,
        provider: RemoteProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.checking || self.engine_applying || self.handle.is_some() {
            return;
        }
        let previous = self.config.remote.provider;
        if previous == provider {
            return;
        }
        let old_base = self.config.base_url.trim().to_string();
        let new_base = provider.default_base();
        if !new_base.is_empty()
            && (old_base.is_empty()
                || old_base == previous.default_base()
                || old_base == tenca::bridge::DEFAULT_BASE)
        {
            self.config.base_url = new_base.to_string();
            self.endpoint.update(cx, |state, cx| {
                state.set_value(new_base, window, cx);
            });
        }
        let old_model = self.config.remote.model.trim().to_string();
        if old_model.is_empty()
            || old_model == previous.default_model()
            || (previous == RemoteProvider::OpenAiCompatible && old_model == "tenca")
        {
            let model = provider.default_model().to_string();
            self.config.remote.model = model.clone();
            self.remote_model
                .update(cx, |state, cx| state.set_value(model, window, cx));
        }
        self.config.remote.provider = provider;
        self.config.save();
        self.notice = None;
        cx.notify();
    }

    pub(crate) fn watch_engine(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let model_ids: Vec<String> = self
            .engine_models
            .iter()
            .map(|model| model.id.clone())
            .collect();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(1500))
                        .await;
                    let base = match this.update(&mut cx, |this, _| this.effective_base()) {
                        Ok(base) => base,
                        Err(_) => break,
                    };
                    let engine = engine.clone();
                    let ids = model_ids.clone();
                    let (status, cache, downloads) = cx
                        .background_executor()
                        .spawn(async move {
                            let status = engine.refresh(&base);
                            let cache = tenca::engine::cached_model_ids(&ids);
                            let downloads = engine.downloads();
                            (status, cache, downloads)
                        })
                        .await;
                    let alive = this
                        .update(&mut cx, |this, cx| {
                            let now = Instant::now();
                            if let Some(download) = &status.download {
                                this.observe_download(&status.configured_model, download, now);
                            }
                            let observed = downloads.clone();
                            for (model, state) in &observed {
                                this.observe_download(model, state, now);
                            }
                            let mut changed = false;
                            if this.engine_status != status {
                                this.engine_status = status;
                                changed = true;
                            }
                            if this.model_cache != cache {
                                this.model_cache = cache;
                                changed = true;
                            }
                            if this.model_downloads != downloads {
                                this.model_downloads = downloads;
                                changed = true;
                            }
                            if changed {
                                cx.notify();
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn observe_download(&mut self, model: &str, state: &DownloadState, now: Instant) {
        if state.total == 0 && state.downloaded == 0 {
            return;
        }
        let rate = self
            .download_rates
            .entry(model.to_string())
            .or_insert_with(|| DownloadRate::tracking(state.downloaded, now));
        rate.observe(state.downloaded, now);
    }

    pub(crate) fn download_rate(&self, model: &str) -> f64 {
        self.download_rates
            .get(model)
            .map(|rate| rate.speed)
            .unwrap_or(0.0)
    }

    pub(crate) fn download_model(&mut self, model: String, label: String, cx: &mut Context<Self>) {
        if self.engine_applying || self.checking {
            return;
        }
        if let Err(err) = self.engine.start_model_download(&model) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.model_downloads
            .insert(model.clone(), DownloadState::default());
        self.download_rates
            .insert(model.clone(), DownloadRate::starting(Instant::now()));
        self.notice = Some(Notice::info_args(
            "Downloading {label}…",
            &[("label", label.clone().into())],
        ));
        cx.notify();

        let engine = self.engine.clone();
        let worker_model = model.clone();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(150))
                        .await;
                    let progress = engine.model_download(&worker_model);
                    let result = engine.take_model_download_result(&worker_model);
                    let done = this.update(&mut cx, |this, cx| {
                        let model = worker_model.clone();
                        let label = label.clone();
                        if let Some(progress) = progress.clone() {
                            this.observe_download(&model, &progress, Instant::now());
                            let speed = this.download_rate(&model);
                            this.model_downloads.insert(model.clone(), progress.clone());
                            let message = tr!(
                                "Downloading {label}: {status}",
                                label = label,
                                status = download_status(&progress, speed, false)
                            );
                            let fraction = Some(progress.fraction());
                            if let Some(notice) = &mut this.notice {
                                if notice.message.render() != message || notice.progress != fraction
                                {
                                    notice.message = NoticeMessage::text(message);
                                    notice.progress = fraction;
                                    cx.notify();
                                }
                            }
                            false
                        } else if let Some(result) = result {
                            this.model_downloads.remove(&model);
                            this.download_rates.remove(&model);
                            match result {
                                Ok(()) => {
                                    this.model_cache.insert(model, true);
                                    this.notice = Some(Notice::success_args(
                                        "Downloaded {label}.",
                                        &[("label", label.into())],
                                    ));
                                }
                                Err(err) => {
                                    this.notice = Some(Notice::error_args(
                                        "Couldn't download {label}. {error}",
                                        &[("label", label.into()), ("error", err.into())],
                                        None,
                                    ));
                                }
                            }
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    });
                    match done {
                        Ok(true) | Err(_) => break,
                        Ok(false) => {}
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn delete_model_cache(
        &mut self,
        model: String,
        label: String,
        cx: &mut Context<Self>,
    ) {
        if self.engine_applying || self.checking {
            return;
        }
        match self.engine.delete_model(&model) {
            Ok(freed) => {
                self.model_cache.insert(model.clone(), false);
                self.model_downloads.remove(&model);
                self.download_rates.remove(&model);
                if freed > 0 {
                    self.notice = Some(Notice::success_args(
                        "Deleted {label} (freed {size}).",
                        &[
                            ("label", label.into()),
                            ("size", uninstall::human_size(freed).into()),
                        ],
                    ));
                } else {
                    self.notice = Some(Notice::success_args(
                        "Deleted {label}.",
                        &[("label", label.into())],
                    ));
                }
                cx.notify();
            }
            Err(err) => {
                self.notice = Some(Notice::error(err.to_string(), None));
                cx.notify();
            }
        }
    }

    pub(crate) fn apply_engine_model(&mut self, cx: &mut Context<Self>) {
        if self.engine_applying || self.checking || self.handle.is_some() || !self.local_mode() {
            return;
        }
        let base = self.effective_base();
        let model = self.engine_model.read(cx).value().trim().to_string();
        if model.is_empty() {
            self.notice = Some(Notice::error_key(
                "Choose a model or type a model ID first.",
                None,
            ));
            cx.notify();
            return;
        }
        let normalized = tenca::engine::normalize_model(&model);
        if let Some(entry) = self
            .engine_models
            .iter()
            .find(|entry| entry.id == normalized)
        {
            if !tenca::engine::model_is_cached(&entry.id) {
                let label = if entry.label.is_empty() {
                    entry.id.clone()
                } else {
                    entry.label.clone()
                };
                self.notice = Some(Notice::error_args(
                    "Download {label} before selecting it, or type a custom model id or path.",
                    &[("label", label.into())],
                    None,
                ));
                cx.notify();
                return;
            }
        }
        self.engine_applying = true;
        self.notice = Some(Notice::info_key("Applying engine settings…"));
        cx.notify();

        let engine = self.engine.clone();
        let work_base = base.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        std::thread::spawn(move || {
            let _ = tx.send(
                engine
                    .apply_model(&work_base, &model)
                    .map_err(|err| format!("{err}")),
            );
        });

        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    match rx.try_recv() {
                        Ok(result) => {
                            this.update(&mut cx, |this, cx| {
                                this.engine_applying = false;
                                this.engine_status = this.engine.status(&base);
                                match result {
                                    Ok(()) => {
                                        this.notice = Some(Notice::success_args(
                                            "Local engine ready with {model}.",
                                            &[("model", this.engine_status.model.clone().into())],
                                        ));
                                    }
                                    Err(err) => {
                                        this.notice = Some(Notice::error(err, None));
                                    }
                                }
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            this.update(&mut cx, |this, cx| {
                                if !this.engine_applying {
                                    return;
                                }
                                let status = this.engine.status(&base);
                                if let Some(download) = &status.download {
                                    this.observe_download(
                                        &status.configured_model,
                                        download,
                                        Instant::now(),
                                    );
                                }
                                let speed = this.download_rate(&status.configured_model);
                                let (message, progress) = engine_notice(&status, speed);
                                if let Some(notice) = &mut this.notice {
                                    if notice.message.render() != message
                                        || notice.progress != progress
                                    {
                                        notice.message = NoticeMessage::text(message);
                                        notice.progress = progress;
                                        cx.notify();
                                    }
                                }
                            })
                            .ok();
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            this.update(&mut cx, |this, cx| {
                                this.engine_applying = false;
                                this.engine_status = this.engine.status(&base);
                                this.notice = Some(Notice::error_key(
                                    "Local engine setup stopped unexpectedly. Try again.",
                                    None,
                                ));
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }
}
