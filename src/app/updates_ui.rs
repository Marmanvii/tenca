use crate::app::prelude::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.update_in_flight || matches!(self.update, UpdateState::Downloading(_)) {
            return;
        }
        self.update_in_flight = true;
        self.update = UpdateState::Checking;
        cx.notify();
        self.spawn_update_check(true, cx);
    }

    pub(crate) fn start_auto_updates(&mut self, cx: &mut Context<Self>) {
        if self.auto_updates_started || !updates::supported() {
            return;
        }
        self.auto_updates_started = true;
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                // Check on every launch so a release published since the last
                // run is found even when it is within the daily interval.
                let alive = this
                    .update(&mut cx, |this, cx| this.auto_check_updates(true, cx))
                    .is_ok();
                if !alive {
                    return;
                }
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(1800))
                        .await;
                    let alive = this
                        .update(&mut cx, |this, cx| this.auto_check_updates(false, cx))
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn auto_check_updates(&mut self, force: bool, cx: &mut Context<Self>) {
        if !updates::supported()
            || self.config.updates.auto_check != Some(true)
            || self.update_in_flight
            || self.handle.is_some()
            || self.finishing.is_some()
            || self.checking
            || self.live
        {
            return;
        }
        if matches!(
            self.update,
            UpdateState::Downloading(_) | UpdateState::Ready(_, _) | UpdateState::Available(_)
        ) {
            return;
        }
        if !force && !updates::auto_check_due(self.config.updates.last_checked, updates::now_unix())
        {
            return;
        }
        self.update_in_flight = true;
        self.spawn_update_check(false, cx);
    }

    pub(crate) fn spawn_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        let (tx, rx) = std::sync::mpsc::channel::<Result<Option<updates::Release>, String>>();
        std::thread::spawn(move || {
            let _ = tx.send(updates::check().map_err(|err| err.to_string()));
        });
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    match rx.try_recv() {
                        Ok(result) => {
                            this.update(&mut cx, |this, cx| {
                                this.finish_update_check(result, manual);
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(80))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            if manual {
                                this.update(&mut cx, |this, cx| {
                                    this.update_in_flight = false;
                                    this.update = UpdateState::Failed(NoticeMessage::key(
                                        "Couldn't check for updates. Try again.",
                                    ));
                                    cx.notify();
                                })
                                .ok();
                            } else {
                                this.update(&mut cx, |this, _| {
                                    this.update_in_flight = false;
                                })
                                .ok();
                            }
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn finish_update_check(
        &mut self,
        result: Result<Option<updates::Release>, String>,
        manual: bool,
    ) {
        self.update_in_flight = false;
        let now = updates::now_unix();
        match result {
            Ok(Some(release)) => {
                if !matches!(
                    self.update,
                    UpdateState::Downloading(_) | UpdateState::Ready(_, _)
                ) {
                    self.update = UpdateState::Available(release.clone());
                }
                self.config.updates.last_checked = Some(now);
                self.config.save();
                if !manual {
                    self.announce_update(&release);
                }
            }
            Ok(None) => {
                if !matches!(
                    self.update,
                    UpdateState::Downloading(_) | UpdateState::Ready(_, _)
                ) {
                    self.update = UpdateState::Latest;
                }
                self.config.updates.last_checked = Some(now);
                self.config.save();
            }
            Err(err) => {
                if manual {
                    self.update = UpdateState::Failed(NoticeMessage::text(err));
                }
                // Leave `last_checked` alone for automatic checks so the
                // periodic loop retries after a transient network failure.
            }
        }
    }

    pub(crate) fn announce_update(&mut self, release: &updates::Release) {
        if self.config.updates.auto_check != Some(true) {
            return;
        }
        if self.config.updates.notified_version.as_deref() == Some(release.version.as_str()) {
            return;
        }
        self.config.updates.notified_version = Some(release.version.clone());
        self.config.save();
        platform::notify(
            &tr!("Tenca update available"),
            &tr!(
                "Tenca {version} is available to download.",
                version = release.version
            ),
        );
    }

    pub(crate) fn set_auto_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.config.updates.auto_check = Some(enabled);
        self.config.save();
        if enabled {
            if let UpdateState::Available(release) = self.update.clone() {
                self.announce_update(&release);
            } else {
                self.auto_check_updates(true, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn download_update(&mut self, release: updates::Release, cx: &mut Context<Self>) {
        if matches!(self.update, UpdateState::Downloading(_)) {
            return;
        }
        self.update = UpdateState::Downloading(release.clone());
        cx.notify();
        let (tx, rx) = std::sync::mpsc::channel::<Result<(PathBuf, String), String>>();
        std::thread::spawn(move || {
            let version = release.version.clone();
            let _ = tx.send(
                updates::download(&release)
                    .map(|path| (path, version))
                    .map_err(|err| err.to_string()),
            );
        });
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    match rx.try_recv() {
                        Ok(result) => {
                            this.update(&mut cx, |this, cx| {
                                this.update = match result {
                                    Ok((path, version)) => UpdateState::Ready(path, version),
                                    Err(err) => UpdateState::Failed(NoticeMessage::text(err)),
                                };
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(80))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            this.update(&mut cx, |this, cx| {
                                this.update = UpdateState::Failed(NoticeMessage::key(
                                    "The update download stopped unexpectedly. Try again.",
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

    pub(crate) fn apply_update(
        &mut self,
        archive: PathBuf,
        version: String,
        cx: &mut Context<Self>,
    ) {
        match updates::apply(&archive) {
            Ok(()) => cx.quit(),
            Err(err) => {
                self.update = UpdateState::Failed(NoticeMessage::args(
                    "Couldn't install version {version}. {error}",
                    &[
                        ("version", version.into()),
                        ("error", err.to_string().into()),
                    ],
                ));
                cx.notify();
            }
        }
    }
}
