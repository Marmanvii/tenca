use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

pub(crate) fn toast_palette(kind: NoticeKind, cx: &mut Context<Tenca>) -> (Hsla, Hsla, Hsla) {
    let accent = match kind {
        NoticeKind::Info => cx.theme().info,
        NoticeKind::Success => cx.theme().success,
        NoticeKind::Warning => cx.theme().warning,
        NoticeKind::Error => cx.theme().danger,
    };
    let tint = match kind {
        NoticeKind::Warning => 0.22,
        NoticeKind::Error => 0.14,
        NoticeKind::Info | NoticeKind::Success => 0.16,
    };
    let fill = cx.theme().popover.blend(accent.opacity(tint));
    let icon = if kind == NoticeKind::Warning {
        cx.theme().foreground
    } else {
        accent
    };
    (accent, fill, icon)
}

fn toast_animated(key: &str, closing: bool, body: Div) -> AnyElement {
    let frame = div().relative().w_full().child(body);
    if closing {
        frame
            .with_animation(
                format!("toast-out-{key}"),
                Animation::new(Duration::from_millis(160))
                    .with_easing(ease_out_cubic)
                    .with_max_fps(60.0),
                |el, delta| el.opacity(1.0 - delta).top(px(4.0 * delta)),
            )
            .into_any_element()
    } else {
        frame
            .with_animation(
                format!("toast-in-{key}"),
                Animation::new(Duration::from_millis(180))
                    .with_easing(ease_out_cubic)
                    .with_max_fps(60.0),
                |el, delta| el.opacity(delta).top(px(6.0 * (1.0 - delta))),
            )
            .into_any_element()
    }
}

impl Tenca {
    pub(crate) fn recording_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.handle.as_ref()?;
        let elapsed = self
            .started
            .map(|started| started.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        Some(
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().danger.opacity(0.35))
                .bg(cx.theme().danger.opacity(0.06))
                .px_4()
                .py_3()
                .child(
                    div()
                        .w(px(8.))
                        .h(px(8.))
                        .rounded_full()
                        .bg(cx.theme().danger),
                )
                .child(
                    Label::new(tr!("Recording in progress: {time}", time = clock(elapsed)))
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(div().flex_1())
                .child(
                    Button::new("open-live")
                        .compact()
                        .label(tr!("Open live"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.live = true;
                            cx.notify();
                        })),
                ),
        )
    }

    pub(crate) fn dismiss_toast(&mut self, key: String, cx: &mut Context<Self>) {
        self.begin_toast_close(key, cx);
    }

    fn schedule_toast_timeout(&mut self, key: String, timeout: Duration, cx: &mut Context<Self>) {
        if self.toast_closing.contains(&key) || !self.toast_scheduled.insert(key.clone()) {
            return;
        }
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                cx.background_executor().timer(timeout).await;
                let _ = this.update(&mut cx, |this, cx| {
                    if this.toast_scheduled.remove(&key) && !this.toast_closing.contains(&key) {
                        this.begin_toast_close(key.clone(), cx);
                    }
                });
            }
        })
        .detach();
    }

    fn begin_toast_close(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.toast_closing.insert(key.clone()) {
            return;
        }
        cx.notify();
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                cx.background_executor()
                    .timer(Duration::from_millis(160))
                    .await;
                let _ = this.update(&mut cx, |this, cx| {
                    if this.toast_closing.remove(&key) {
                        this.remove_toast(&key, cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn remove_toast(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(id) = key
            .strip_prefix("notice-")
            .and_then(|id| id.parse::<u64>().ok())
        {
            if self.notice.as_ref().is_some_and(|notice| notice.id() == id) {
                self.notice = None;
            }
        } else if let Some(id) = key
            .strip_prefix("undo-summary-")
            .and_then(|id| id.parse::<u64>().ok())
        {
            if self
                .undo_summary
                .as_ref()
                .is_some_and(|undo| undo.id == id)
            {
                self.undo_summary = None;
            }
        } else if let Some(id) = key
            .strip_prefix("undo-note-")
            .and_then(|id| id.parse::<u64>().ok())
        {
            if self.undo_note.as_ref().is_some_and(|undo| undo.id == id) {
                self.undo_note = None;
            }
        } else if key == "confirm-delete" {
            self.confirm_delete = false;
        } else if key == "confirm-audio-delete" {
            self.confirm_audio_delete = false;
        } else if let Some(version) = key.strip_prefix("update-available-") {
            self.config.updates.dismissed_version = Some(version.to_string());
            self.config.save();
        } else if key == "update-consent" {
            self.set_auto_updates(false, cx);
        }
    }

    pub(crate) fn toast_overlay(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let mut entries: Vec<(String, Option<Duration>, Div)> = Vec::new();
        if !matches!(self.route, Route::Welcome | Route::Settings)
            && self.handle.is_none()
            && self.finishing.is_none()
            && !self.checking
            && !self.live
        {
            if let UpdateState::Available(release) = &self.update {
                if self.config.updates.dismissed_version.as_deref()
                    != Some(release.version.as_str())
                {
                    let key = format!("update-available-{}", release.version);
                    entries.push((key, None, update_available_banner(release, cx)));
                }
            }
            if self.config.updates.auto_check.is_none()
                && updates::supported()
                && !matches!(self.update, UpdateState::Available(_))
            {
                entries.push((
                    "update-consent".to_string(),
                    None,
                    update_consent_banner(cx),
                ));
            }
        }
        if let Some(notice) = &self.notice {
            entries.push((
                format!("notice-{}", notice.id()),
                notice.timeout(),
                notice_banner(notice, cx),
            ));
        }
        if let Route::Meeting(path) = self.route.clone() {
            if let Some(banner) = self.meeting_delete_banner(&path, cx) {
                entries.push(("confirm-delete".to_string(), None, banner));
            }
            let has_audio = session::audio_path(&path).is_file();
            if let Some(banner) = self.meeting_audio_delete_banner(&path, has_audio, cx) {
                entries.push(("confirm-audio-delete".to_string(), None, banner));
            }
            if let Some(id) = self
                .undo_note
                .as_ref()
                .filter(|undo| undo.path.as_path() == path.as_path())
                .map(|undo| undo.id)
            {
                if let Some(banner) = self.meeting_note_undo_banner(&path, cx) {
                    entries.push((
                        format!("undo-note-{id}"),
                        Some(Duration::from_secs(8)),
                        banner,
                    ));
                }
            }
            if let Some(id) = self
                .undo_summary
                .as_ref()
                .filter(|undo| undo.path.as_path() == path.as_path())
                .map(|undo| undo.id)
            {
                if let Some(banner) = self.meeting_summary_undo_banner(&path, cx) {
                    entries.push((
                        format!("undo-summary-{id}"),
                        Some(Duration::from_secs(8)),
                        banner,
                    ));
                }
            }
        }
        let mut toasts: Vec<AnyElement> = Vec::new();
        for (key, timeout, body) in entries {
            if let Some(timeout) = timeout {
                self.schedule_toast_timeout(key.clone(), timeout, cx);
            }
            let closing = self.toast_closing.contains(&key);
            toasts.push(toast_animated(&key, closing, body));
        }
        (!toasts.is_empty()).then(|| {
            div()
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .bottom(px(20.))
                .h_flex()
                .justify_center()
                .px(px(24.))
                .child(
                    div()
                        .v_flex()
                        .gap_2()
                        .w_full()
                        .max_w(px(640.))
                        .children(toasts),
                )
        })
    }
}

pub(crate) fn update_available_banner(release: &updates::Release, cx: &mut Context<Tenca>) -> Div {
    let version = release.version.clone();
    let version_key = version.clone();
    let version_label = tr!("Tenca {version} is available", version = version);
    let muted = cx.theme().muted_foreground;
    let (accent, fill, icon_color) = toast_palette(NoticeKind::Info, cx);
    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(accent.opacity(0.35))
        .bg(fill)
        .shadow_sm()
        .pl(px(16.))
        .pr(px(10.))
        .py_3()
        .child(Icon::new(IconName::Download).text_color(icon_color))
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(version_label)
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    Label::new(tr!("Open Settings to download and install it. Nothing changes until you choose to update."))
                        .text_xs()
                        .text_color(muted),
                ),
        )
        .child(
            Button::new("update-banner-open")
                .primary()
                .compact()
                .label(tr!("Open Settings"))
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.finishing.is_some() {
                        this.live = true;
                    } else {
                        this.stop_playback();
                        this.route = Route::Settings;
                        this.settings_section = SettingsSection::App;
                        this.live = false;
                    }
                    cx.notify();
                })),
        )
        .child(toast_close_button(
            format!("update-available-{version_key}"),
            cx,
        ))
}

pub(crate) fn update_consent_banner(cx: &mut Context<Tenca>) -> Div {
    let muted = cx.theme().muted_foreground;
    let (accent, fill, icon_color) = toast_palette(NoticeKind::Warning, cx);
    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(accent.opacity(0.40))
        .bg(fill)
        .shadow_sm()
        .pl(px(16.))
        .pr(px(10.))
        .py_3()
        .child(Icon::new(IconName::Bell).text_color(icon_color))
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(tr!("Check for updates automatically?"))
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    Label::new(tr!("Tenca can ask GitHub once a day and notify you when a new version is available. Nothing is downloaded unless you choose to update."))
                        .text_xs()
                        .text_color(muted),
                ),
        )
        .child(
            Button::new("auto-updates-enable")
                .primary()
                .compact()
                .label(tr!("Enable updates"))
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_updates(true, cx))),
        )
        .child(
            ghost_button("auto-updates-decline")
                .label(tr!("Not now"))
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_updates(false, cx))),
        )
        .child(toast_close_button("update-consent".to_string(), cx))
}

pub(crate) fn notice_banner(notice: &Notice, cx: &mut Context<Tenca>) -> Div {
    let (accent, fill, icon_color) = toast_palette(notice.kind, cx);
    let icon = match notice.kind {
        NoticeKind::Error => IconName::CircleAlert,
        NoticeKind::Success => IconName::CircleCheck,
        NoticeKind::Warning => IconName::TriangleAlert,
        NoticeKind::Info => IconName::Info,
    };

    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(accent.opacity(0.35))
        .bg(fill)
        .shadow_sm()
        .pl(px(16.))
        .pr(px(10.))
        .py_2()
        .child(Icon::new(icon).text_color(icon_color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .v_flex()
                .gap_2()
                .child(Label::new(notice.message.render()).text_sm())
                .children(notice.progress.map(|fraction| {
                    progress_bar(
                        "notice-progress",
                        tr!("Task progress"),
                        fraction,
                        fraction <= 0.0,
                        cx,
                    )
                })),
        )
        .children(notice.fix.map(|url| {
            Button::new("notice-fix")
                .compact()
                .label(tr!("Open Settings"))
                .on_click(move |_, _, _| {
                    platform::open(url);
                })
        }))
        .child(toast_close_button(
            format!("notice-{}", notice.id()),
            cx,
        ))
}
