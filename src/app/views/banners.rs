use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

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

    pub(crate) fn toast_overlay(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let mut toasts: Vec<AnyElement> = Vec::new();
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
                    toasts.push(update_available_banner(release, cx).into_any_element());
                }
            }
            if self.config.updates.auto_check.is_none()
                && updates::supported()
                && !matches!(self.update, UpdateState::Available(_))
            {
                toasts.push(update_consent_banner(cx).into_any_element());
            }
        }
        if let Some(notice) = &self.notice {
            toasts.push(notice_banner(notice, cx).into_any_element());
        }
        if let Route::Meeting(path) = self.route.clone() {
            if let Some(banner) = self.meeting_delete_banner(&path, cx) {
                toasts.push(banner.into_any_element());
            }
            let has_audio = session::audio_path(&path).is_file();
            if let Some(banner) = self.meeting_audio_delete_banner(&path, has_audio, cx) {
                toasts.push(banner.into_any_element());
            }
            if let Some(banner) = self.meeting_note_undo_banner(&path, cx) {
                toasts.push(banner.into_any_element());
            }
            if let Some(banner) = self.meeting_summary_undo_banner(&path, cx) {
                toasts.push(banner.into_any_element());
            }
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
    let version_label = tr!("Tenca {version} is available", version = version);
    let dismiss_version = version.clone();
    let primary = cx.theme().primary;
    let muted = cx.theme().muted_foreground;
    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(primary.opacity(0.28))
        .bg(cx.theme().popover)
        .shadow_sm()
        .px_4()
        .py_3()
        .child(Icon::new(IconName::Download).text_color(primary))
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
        .child(
            ghost_button("update-banner-dismiss")
                .icon(IconName::X)
                .tooltip(tr!("Dismiss"))
                .accessibility_label(tr!("Dismiss update notice"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.config.updates.dismissed_version = Some(dismiss_version.clone());
                    this.config.save();
                    cx.notify();
                })),
        )
}

pub(crate) fn update_consent_banner(cx: &mut Context<Tenca>) -> Div {
    let muted = cx.theme().muted_foreground;
    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .shadow_sm()
        .px_4()
        .py_3()
        .child(Icon::new(IconName::Bell).text_color(muted))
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
}

pub(crate) fn notice_banner(notice: &Notice, cx: &mut Context<Tenca>) -> Div {
    let error = notice.kind == NoticeKind::Error;
    let accent = if error {
        cx.theme().danger
    } else {
        cx.theme().info
    };
    let border = accent.opacity(0.30);
    let icon_color = accent;
    let icon = if error {
        IconName::CircleAlert
    } else {
        IconName::Info
    };

    div()
        .h_flex()
        .items_start()
        .gap_3()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .bg(cx.theme().popover)
        .shadow_sm()
        .px_4()
        .py_3()
        .child(Icon::new(icon).text_color(icon_color).mt(px(2.)))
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
}
