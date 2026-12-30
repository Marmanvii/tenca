use crate::app::meters::AudioMeters;
use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn start(&mut self, cx: &mut Context<Self>) {
        if self.handle.is_some() {
            self.live = true;
            cx.notify();
            return;
        }
        if self.checking {
            self.live = true;
            cx.notify();
            return;
        }
        if self.engine_applying {
            self.notice = Some(Notice::warning_key(
                "Finish applying the engine settings before starting a meeting.",
            ));
            cx.notify();
            return;
        }
        self.stop_playback();
        if self.local_mode() {
            let model = self.engine.reload_config().model;
            let normalized = tenca::engine::normalize_model(&model);
            if let Some(entry) = self
                .engine_models
                .iter()
                .find(|entry| entry.id == normalized)
            {
                let cached = tenca::engine::model_is_cached(&entry.id)
                    || (self.engine_status.running && self.engine_status.model == entry.id);
                if !cached {
                    let label = if entry.label.is_empty() {
                        entry.id.clone()
                    } else {
                        entry.label.clone()
                    };
                    self.notice = Some(Notice::error_args(
                        "Download {label} before starting a meeting, or choose a downloaded model in Settings.",
                        &[("label", label.into())],
                        None,
                    ));
                    cx.notify();
                    return;
                }
            }
        } else {
            let base = self.effective_base();
            if let Err(err) = tenca::remote::validate(&base, &self.config.remote) {
                self.notice = Some(Notice::error(err.to_string(), None));
                cx.notify();
                return;
            }
        }
        self.checking = true;
        self.live = true;
        let base = self.effective_base();
        let remote_config = if self.local_mode() {
            None
        } else {
            Some(self.config.remote.clone())
        };
        self.notice = Some(Notice::info_key(
            "Checking the endpoint, permissions and input…",
        ));
        self.sync_tray();
        cx.notify();

        let engine = self.engine.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Prep>();
        let work_base = base.clone();
        std::thread::spawn(move || {
            let result = match engine.ensure(&work_base) {
                Ok(()) => {
                    let _ = tx.send(Prep::Phase(PrepPhase::CheckingPermissions));
                    Ok(match &remote_config {
                        Some(remote) => preflight::run_remote(&work_base, remote),
                        None => preflight::run(&work_base),
                    })
                }
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send(Prep::Done(result));
        });

        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let mut phase: Option<PrepPhase> = None;
                loop {
                    match rx.try_recv() {
                        Ok(Prep::Phase(current)) => {
                            phase = Some(current);
                            this.update(&mut cx, |this, cx| {
                                let key = current.key();
                                let unchanged = this
                                    .notice
                                    .as_ref()
                                    .is_some_and(|notice| notice.message.is_key(key));
                                if !unchanged {
                                    this.notice = Some(Notice::info_key(key));
                                    cx.notify();
                                }
                            })
                            .ok();
                        }
                        Ok(Prep::Done(result)) => {
                            this.update(&mut cx, |this, cx| {
                                this.checking = false;
                                this.engine_status = this.engine.status(&base);
                                match result {
                                    Ok(report) if report.ok() => this.begin(cx),
                                    Ok(report) => {
                                        eprintln!("preflight: {}", report.summary());
                                        this.notice =
                                            Some(Notice::error(report.summary(), report.fix()));
                                        cx.notify();
                                    }
                                    Err(err) => {
                                        eprintln!("engine: {err}");
                                        this.notice = Some(Notice::error(err, None));
                                        cx.notify();
                                    }
                                }
                                this.sync_tray();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            if phase.is_none() {
                                this.update(&mut cx, |this, cx| {
                                    let status = this.engine.status(&base);
                                    if let Some(download) = &status.download {
                                        this.observe_download(
                                            &status.configured_model,
                                            download,
                                            Instant::now(),
                                        );
                                    }
                                    let speed = this.download_rate(&status.configured_model);
                                    let (message, progress) = if status.managed {
                                        engine_notice(&status, speed)
                                    } else {
                                        (tr!("Checking the endpoint, permissions and input…"), None)
                                    };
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
                            }
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            this.update(&mut cx, |this, cx| {
                                this.checking = false;
                                this.engine_status = this.engine.status(&base);
                                this.notice = Some(Notice::error_key(
                                    "The local engine stopped unexpectedly. Try again.",
                                    None,
                                ));
                                this.sync_tray();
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

    pub(crate) fn begin(&mut self, cx: &mut Context<Self>) {
        self.flush_note_collapse(cx);
        self.stop_playback();
        let session = match Session::create() {
            Ok(session) => session,
            Err(err) => {
                self.notice = Some(Notice::error(err.to_string(), None));
                cx.notify();
                return;
            }
        };
        let audio_path = session::audio_path(session.path());
        let remote_config = if self.local_mode() {
            None
        } else {
            Some(self.config.remote.clone())
        };
        let streaming = self.config.transcription_mode == TranscriptionMode::Streaming;
        let started = stream::start_with_audio(
            self.effective_base(),
            remote_config,
            Some(audio_path),
            session.file_name(),
            streaming,
        );
        let (handle, lines) = match started {
            Ok(pair) => pair,
            Err(err) => {
                let _ = std::fs::remove_file(session.path());
                self.notice = Some(Notice::error_args(
                    "Couldn't start recording. {error}",
                    &[("error", err.to_string().into())],
                    None,
                ));
                cx.notify();
                return;
            }
        };
        let pump_handle = handle.clone();
        self.meters = Some(cx.new(|_| AudioMeters::new(handle.clone())));
        self.mic_silent = false;
        self.live_tick_last = None;
        self.live_notes_motion = false;
        self.handle = Some(handle);
        self.finishing = None;
        self.notice = None;
        self.confirm_delete = false;
        self.confirm_audio_delete = false;
        self.undo_note = None;
        self.undo_summary = None;
        self.follow_playback = true;
        self.renaming = false;
        self.session = Some(session);
        self.live_scroll = ScrollHandle::new();
        let mode = self.config.transcription_mode;
        self.transcript.update(cx, |transcript, cx| {
            transcript.reset(mode, cx);
        });
        self.notes.clear();
        self.reset_live_chat();
        self.note_enter = None;
        self.pulse_seen.remove("live-notes");
        self.clear_note_edit();
        self.transcript_scroll = ScrollHandle::new();
        self.summary_error = None;
        self.speaker = SpeakerFilter::All;
        self.confirm_delete = false;
        self.live_page_scroll = ScrollHandle::new();
        self.checking = false;
        self.viewing = None;
        self.title_input = None;
        self.live = true;
        self.started = Some(Instant::now());
        self.note_focus_pending = true;
        self.clock(cx);
        self.sync_control_window(cx);
        self.sync_tray();
        cx.notify();
        if streaming {
            pump(lines, pump_handle, cx);
        }
    }

    pub(crate) fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_note_collapse(cx);
        let Some(path) = self.session.as_ref().map(|s| s.path().to_path_buf()) else {
            return;
        };
        let Some(handle) = self.handle.take() else {
            return;
        };
        handle.stop();
        self.close_control_window(cx);
        self.started = None;
        self.meters = None;
        self.mic_silent = false;
        self.note_focus_pending = false;
        self.notice = None;
        self.reset_live_chat();
        let meeting = meeting::read(&path).unwrap_or_default();
        let title = if meeting.title.is_empty() {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| tr!("Meeting"))
        } else {
            meeting.title.clone()
        };
        self.attach_title(&path, title, window, cx);
        if self.config.transcription_mode == TranscriptionMode::Batch {
            let echo_ranges = handle.echo_ranges();
            let base = self.effective_base();
            let remote_config = if self.local_mode() {
                None
            } else {
                Some(self.config.remote.clone())
            };
            let session_id = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default();
            match stream::start_batch(base, remote_config, path.clone(), session_id, echo_ranges) {
                Ok((batch_handle, lines)) => {
                    self.handle = Some(batch_handle.clone());
                    self.finishing = Some(Finishing { path });
                    self.live = true;
                    self.sync_tray();
                    cx.notify();
                    pump(lines, batch_handle, cx);
                }
                Err(err) => {
                    self.finish_meeting(path, cx);
                    self.notice = Some(Notice::error_args(
                        "Couldn't start batch transcription. {error}",
                        &[("error", err.to_string().into())],
                        None,
                    ));
                    cx.notify();
                }
            }
            return;
        }
        if handle.has_work() {
            self.handle = Some(handle);
            self.finishing = Some(Finishing { path });
            self.live = true;
            self.sync_tray();
            cx.notify();
        } else {
            self.finish_meeting(path, cx);
        }
    }

    pub(crate) fn finish_meeting(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.flush_note_collapse(cx);
        self.close_control_window(cx);
        self.session = None;
        self.finishing = None;
        self.handle = None;
        self.refresh_sessions(cx);
        self.notice = None;
        self.started = None;
        self.meters = None;
        self.mic_silent = false;
        self.note_focus_pending = false;
        self.live = false;
        self.reset_live_chat();
        self.sync_tray();
        self.transcript.update(cx, |transcript, cx| {
            transcript.clear(cx);
        });
        self.summary_error = None;
        self.speaker = SpeakerFilter::All;
        self.confirm_delete = false;
        self.confirm_audio_delete = false;
        let mut meeting = meeting::read(&path).unwrap_or_default();
        if meeting.language.is_none() {
            if let Some(language) = summarize::meeting_language(&meeting) {
                meeting.language = Some(language.code().to_string());
                if let Err(err) = meeting::write_language(&path, language.code()) {
                    eprintln!("meeting language: {err:#}");
                }
            }
        }
        let auto = self.config.summary.auto
            && summarize::configured(&self.config.summary)
            && summarize::has_content(&meeting)
            && meeting
                .summary
                .as_ref()
                .map(|summary| summary.markdown.trim().is_empty())
                .unwrap_or(true);
        self.route = Route::Meeting(path.clone());
        self.viewing = Some(Open { meeting });
        self.reset_chat_panel(&path);
        self.tab = Tab::Summary;
        self.renaming = false;
        self.clear_note_edit();
        self.transcript_scroll = ScrollHandle::new();
        self.live_page_scroll = ScrollHandle::new();
        if auto {
            self.generate_summary(path, cx);
        }
        cx.notify();
    }

    pub(crate) fn cancel_finishing(&mut self, cx: &mut Context<Self>) {
        let Some(finishing) = self.finishing.take() else {
            return;
        };
        if let Some(handle) = self.handle.take() {
            handle.cancel();
        }
        self.session = None;
        self.finish_meeting(finishing.path, cx);
    }

    pub(crate) fn ensure_live_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let window_id = window.window_handle().window_id().as_u64();
        if self.live_ticker_windows.contains(&window_id) {
            return;
        }
        self.live_ticker_windows.push(window_id);
        schedule_live_frame(cx.weak_entity(), window_id, window);
    }

    fn live_tick(
        &mut self,
        now: Instant,
        sample_meters: bool,
        animate: bool,
        cx: &mut Context<Self>,
    ) {
        if sample_meters {
            if let Some(meters) = self.meters.clone() {
                meters.update(cx, |meters, cx| {
                    meters.tick(now);
                    cx.notify();
                });
            }
        }
        if !(animate && self.live && self.handle.is_some() && self.finishing.is_none()) {
            return;
        }
        let reduce_motion = cx.reduce_motion();
        self.transcript.update(cx, |transcript, cx| {
            if transcript.wants_frames(now, reduce_motion) {
                cx.notify();
            }
        });
        let notes_motion = self.notes_motion_active(reduce_motion);
        if notes_motion || self.live_notes_motion {
            self.notes_view.update(cx, |_, cx| cx.notify());
        }
        self.live_notes_motion = notes_motion;
        if !reduce_motion {
            // Repaint the header every display frame so the recording dot pulses at the
            // display refresh rate instead of the 30 Hz meter sampling cadence.
            cx.notify();
        }
    }

    pub(crate) fn clock(&mut self, cx: &mut Context<Self>) {
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let mut last_second: Option<u64> = None;
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    let updated = this.update(&mut cx, |this, cx| {
                        if this.handle.is_none() || this.finishing.is_some() {
                            return false;
                        }
                        let second = this.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
                        let silent = this
                            .meters
                            .as_ref()
                            .map(|meters| meters.read(cx).mic_silent())
                            .unwrap_or(false);
                        let mut changed = false;
                        if silent != this.mic_silent {
                            this.mic_silent = silent;
                            changed = true;
                        }
                        if last_second != Some(second) {
                            last_second = Some(second);
                            this.sync_tray();
                            changed = true;
                        }
                        if changed {
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(updated, Ok(true)) {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn autostart(&mut self, cx: &mut Context<Self>) {
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                cx.background_executor()
                    .timer(Duration::from_millis(800))
                    .await;
                this.update(&mut cx, |this, cx| this.start(cx)).ok();
            }
        })
        .detach();
    }
}

fn schedule_live_frame(weak: WeakEntity<Tenca>, window_id: u64, window: &mut Window) {
    window.on_next_frame(move |window, cx| {
        let (meter_period, meter_tolerance) =
            crate::app::meters::meter_update_period(window.refresh_interval(cx));
        let now = Instant::now();
        let next = weak.clone();
        let alive = weak
            .update(cx, |this, cx| {
                let is_main = this.main_window.window_id().as_u64() == window_id;
                let keep =
                    this.handle.is_some() && this.meters.is_some() && (!is_main || this.live);
                if !keep {
                    this.live_ticker_windows.retain(|id| *id != window_id);
                    return false;
                }
                let sample_meters = this.live_tick_last.map_or(true, |last| {
                    now.duration_since(last) + meter_tolerance >= meter_period
                });
                if sample_meters {
                    this.live_tick_last = Some(now);
                }
                this.live_tick(now, sample_meters, is_main, cx);
                true
            })
            .unwrap_or(false);
        if alive {
            schedule_live_frame(next, window_id, window);
        }
    });
}

pub(crate) fn pump(lines: Receiver<Line>, handle: Handle, cx: &mut Context<Tenca>) {
    cx.spawn(|this: WeakEntity<Tenca>, cx: &mut AsyncApp| {
        let mut cx = cx.clone();
        async move {
            loop {
                let mut disconnected = false;
                loop {
                    match lines.try_recv() {
                        Ok(line) => {
                            let updated = this.update(&mut cx, |this, cx| {
                                if this.session.is_none() {
                                    return;
                                }
                                if let Some(session) = this.session.as_mut() {
                                    if let Err(err) = session.append(
                                        line.channel,
                                        line.speaker,
                                        line.at,
                                        &line.text,
                                    ) {
                                        eprintln!("session: {err:#}");
                                        this.notice = Some(Notice::error(err.to_string(), None));
                                    }
                                }
                                this.transcript
                                    .update(cx, |transcript, cx| transcript.push(line, cx));
                                if this.finishing.is_some()
                                    && this.live_scroll.max_offset().y + this.live_scroll.offset().y
                                        <= px(24.)
                                {
                                    this.live_scroll.scroll_to_bottom();
                                }
                                cx.notify();
                            });
                            handle.line_consumed();
                            if updated.is_err() {
                                return;
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            disconnected = true;
                            break;
                        }
                    }
                }
                if disconnected {
                    let error = handle.error();
                    let _ = this.update(&mut cx, |this, cx| {
                        if let Some(finishing) = this.finishing.take() {
                            this.finish_meeting(finishing.path, cx);
                            if let Some(message) = error {
                                this.notice = Some(Notice::error_args(
                                    "Transcription failed. {message}",
                                    &[("message", message.into())],
                                    None,
                                ));
                                cx.notify();
                            }
                        }
                    });
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
            }
        }
    })
    .detach();
}
