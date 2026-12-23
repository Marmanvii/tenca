use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;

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
                    Label::new(format!("Recording in progress · {}", clock(elapsed)))
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(div().flex_1())
                .child(
                    Button::new("open-live")
                        .compact()
                        .label("Open live")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.live = true;
                            cx.notify();
                        })),
                ),
        )
    }

    pub(crate) fn notice_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        let mut banners: Vec<AnyElement> = Vec::new();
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
                    banners.push(update_available_banner(release, cx).into_any_element());
                }
            }
            if self.config.updates.auto_check.is_none()
                && updates::supported()
                && !matches!(self.update, UpdateState::Available(_))
            {
                banners.push(update_consent_banner(cx).into_any_element());
            }
        }
        if let Some(notice) = &self.notice {
            banners.push(notice_banner(notice, cx).into_any_element());
        }
        (!banners.is_empty()).then(|| div().v_flex().gap_3().w_full().children(banners))
    }
}

pub(crate) fn update_available_banner(release: &updates::Release, cx: &mut Context<Tenca>) -> Div {
    let version = release.version.clone();
    let version_label = format!("Tenca {version} is available");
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
        .bg(primary.opacity(0.06))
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
                    Label::new("Open Settings to download and install it. Nothing changes until you choose to update.")
                        .text_xs()
                        .text_color(muted),
                ),
        )
        .child(
            Button::new("update-banner-open")
                .primary()
                .compact()
                .label("Open Settings")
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
            Button::new("update-banner-dismiss")
                .ghost()
                .compact()
                .icon(IconName::X)
                .tooltip("Dismiss")
                .accessibility_label("Dismiss update notice")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.config.updates.dismissed_version = Some(dismiss_version.clone());
                    this.config.save();
                    cx.notify();
                })),
        )
}

pub(crate) fn update_consent_banner(cx: &mut Context<Tenca>) -> Div {
    let primary = cx.theme().primary;
    let muted = cx.theme().muted_foreground;
    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted.opacity(0.5))
        .px_4()
        .py_3()
        .child(Icon::new(IconName::Bell).text_color(primary))
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new("Check for updates automatically?")
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    Label::new("Tenca can ask GitHub once a day and notify you when a new version is available. Nothing is downloaded unless you choose to update.")
                        .text_xs()
                        .text_color(muted),
                ),
        )
        .child(
            Button::new("auto-updates-enable")
                .primary()
                .compact()
                .label("Enable")
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_updates(true, cx))),
        )
        .child(
            Button::new("auto-updates-decline")
                .ghost()
                .compact()
                .label("Not now")
                .on_click(cx.listener(|this, _, _, cx| this.set_auto_updates(false, cx))),
        )
}

pub(crate) fn notice_banner(notice: &Notice, cx: &mut Context<Tenca>) -> Div {
    let error = notice.kind == NoticeKind::Error;
    let border = if error {
        cx.theme().danger.opacity(0.35)
    } else {
        cx.theme().border
    };
    let fill = if error {
        cx.theme().danger.opacity(0.06)
    } else {
        cx.theme().muted
    };
    let icon_color = if error {
        cx.theme().danger
    } else {
        cx.theme().muted_foreground
    };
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
        .bg(fill)
        .px_4()
        .py_3()
        .child(Icon::new(icon).text_color(icon_color).mt(px(2.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .v_flex()
                .gap_2()
                .child(Label::new(notice.message.clone()).text_sm())
                .children(notice.progress.map(|fraction| {
                    progress_bar("notice-progress", "Task progress", fraction, fraction <= 0.0, cx)
                })),
        )
        .children(notice.fix.map(|url| {
            Button::new("notice-fix")
                .compact()
                .label("Open Settings")
                .on_click(move |_, _, _| {
                    platform::open(url);
                })
        }))
}
