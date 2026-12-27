use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;

impl Tenca {
    pub(crate) fn settings_app(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .v_flex()
            .gap_5()
            .w_full()
            .child(self.appearance_card(cx))
            .child(self.about_card(cx))
            .child(self.uninstall_card(cx))
            .into_any_element()
    }

    pub(crate) fn appearance_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let appearance = self.config.ui.appearance;
        settings_surface(cx)
            .child(settings_group_heading(
                "Appearance",
                "Choose a light or dark interface, or follow the system.",
                cx,
            ))
            .child(
                div()
                    .h_flex()
                    .items_stretch()
                    .gap_3()
                    .w_full()
                    .child(settings_option(
                        "appearance-light",
                        IconName::Sun,
                        "Light",
                        "Bright surfaces, dark text.",
                        appearance == AppearanceMode::Light,
                        false,
                        cx,
                        |this, window, cx| {
                            this.set_appearance(AppearanceMode::Light, window, cx)
                        },
                    ))
                    .child(settings_option(
                        "appearance-dark",
                        IconName::Moon,
                        "Dark",
                        "Dim surfaces, light text.",
                        appearance == AppearanceMode::Dark,
                        false,
                        cx,
                        |this, window, cx| {
                            this.set_appearance(AppearanceMode::Dark, window, cx)
                        },
                    ))
                    .child(settings_option(
                        "appearance-system",
                        IconName::Monitor,
                        "System",
                        "Follow the system appearance.",
                        appearance == AppearanceMode::System,
                        false,
                        cx,
                        |this, window, cx| {
                            this.set_appearance(AppearanceMode::System, window, cx)
                        },
                    )),
            )
    }

    pub(crate) fn about_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let version = format!("Version {}", updates::current());
        let (status, status_color, action): (String, Hsla, AnyElement) = if !updates::supported() {
            (
                "Automatic updates are not available in this build.".to_string(),
                cx.theme().muted_foreground,
                div().into_any_element(),
            )
        } else {
            match self.update.clone() {
            UpdateState::Idle => (
                "Check GitHub for a newer release.".to_string(),
                cx.theme().muted_foreground,
                outline_button("check-updates")
                    .label("Check for updates")
                    .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx)))
                    .into_any_element(),
            ),
            UpdateState::Checking => (
                "Checking GitHub for a newer release…".to_string(),
                cx.theme().info,
                outline_button("checking-updates")
                    .loading(true)
                    .disabled(true)
                    .label("Checking…")
                    .into_any_element(),
            ),
            UpdateState::Latest => (
                "You are on the latest version.".to_string(),
                cx.theme().success,
                outline_button("check-updates")
                    .label("Check again")
                    .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx)))
                    .into_any_element(),
            ),
            UpdateState::Available(release) => (
                format!("Version {} is available.", release.version),
                cx.theme().primary,
                Button::new("download-update")
                    .primary()
                    .compact()
                    .label(format!("Download {}", release.version))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_update(release.clone(), cx)
                    }))
                    .into_any_element(),
            ),
            UpdateState::Downloading(release) => (
                format!("Downloading version {}…", release.version),
                cx.theme().info,
                Button::new("downloading-update")
                    .primary()
                    .compact()
                    .loading(true)
                    .disabled(true)
                    .label("Downloading…")
                    .into_any_element(),
            ),
            UpdateState::Ready(archive, version) => {
                let label = format!("Restart to update to {version}");
                (
                    format!("Version {version} is ready to install."),
                    cx.theme().success,
                    Button::new("apply-update")
                        .primary()
                        .compact()
                        .label(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_update(archive.clone(), version.clone(), cx)
                        }))
                        .into_any_element(),
                )
            }
            UpdateState::Failed(err) => (
                err,
                cx.theme().danger,
                outline_button("retry-updates")
                    .label("Try again")
                    .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx)))
                    .into_any_element(),
            ),
            }
        };

        let auto_updates = match self.config.updates.auto_check {
            None => div()
                .v_flex()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .h_flex()
                        .items_start()
                        .gap_3()
                        .w_full()
                        .child(
                            Icon::new(IconName::Bell)
                                .text_color(cx.theme().muted_foreground)
                                .mt(px(2.)),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    Label::new("Check for updates automatically?")
                                        .text_base()
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    Label::new("Allow Tenca to ask GitHub once a day for new releases and notify you when one is available. Nothing is downloaded unless you choose to update.")
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .w_full()
                        .child(
                            Button::new("auto-updates-enable")
                                .primary()
                                .compact()
                                .label("Allow")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_auto_updates(true, cx)
                                })),
                        )
                        .child(
                            ghost_button("auto-updates-decline")
                                .label("No thanks")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_auto_updates(false, cx)
                                })),
                        ),
                ),
            Some(enabled) => div()
                .h_flex()
                .items_center()
                .gap_4()
                .w_full()
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new("Automatic update checks")
                                .text_base()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(
                            Label::new(if enabled {
                                "Tenca checks GitHub when it starts and once a day while open, and notifies you when an update is available."
                            } else {
                                "Off. Tenca only checks when you press Check for updates."
                            })
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    Switch::new("auto-updates-toggle")
                        .checked(enabled)
                        .accessibility_label("Check for updates automatically")
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.set_auto_updates(*checked, cx);
                        })),
                ),
        };

        settings_surface(cx)
            .gap_3()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .min_w_0()
                            .child(
                                Label::new("Tenca")
                                    .text_base()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new(version)
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        ghost_button("open-repo")
                            .label("GitHub")
                            .on_click(|_, _, _| {
                                platform::open("https://github.com/Marmanvii/tenca");
                            }),
                    ),
            )
            .child(divider(cx))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Label::new("Updates")
                                    .text_base()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new(status)
                                    .text_sm()
                                    .text_color(status_color),
                            ),
                    )
                    .child(action),
            )
            .child(divider(cx))
            .child(auto_updates)
    }

    pub(crate) fn uninstall_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let support_size =
            uninstall::human_size(uninstall::dir_size(&uninstall::support_dir()));
        let meetings_size =
            uninstall::human_size(uninstall::dir_size(&uninstall::documents_dir()));
        let brew = uninstall::installed_by_brew();
        let mut panel = div()
            .v_flex()
            .w_full()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().danger.opacity(if self.confirm_uninstall {
                0.5
            } else {
                0.28
            }))
            .bg(cx.theme().danger.opacity(if self.confirm_uninstall {
                0.06
            } else {
                0.03
            }))
            .p_4()
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap_3()
                    .w_full()
                    .child(
                        Icon::new(IconName::Trash)
                            .text_color(cx.theme().danger)
                            .mt(px(2.)),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Label::new("Uninstall Tenca")
                                    .text_base()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new("Remove Tenca and its settings. Meetings stay in Documents unless you choose to delete them.")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            );
        if brew {
            panel = panel.child(
                Label::new("Installed with Homebrew. Run brew uninstall --cask tenca afterwards so Homebrew's receipt stays accurate.")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        if self.confirm_uninstall {
            panel = panel
                .child(divider(cx))
                .child(
                    Label::new(format!(
                        "The app and settings ({support_size}) are removed. Meetings in Documents ({meetings_size}) are removed only if you turn this on."
                    ))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
                )
                .child(
                    Switch::new("delete-meetings")
                        .checked(self.delete_meetings)
                        .label("Also delete my meetings")
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.delete_meetings = *checked;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .child(
                            Button::new("confirm-uninstall")
                                .danger()
                                .compact()
                                .label("Uninstall Tenca")
                                .on_click(cx.listener(|this, _, _, cx| this.uninstall_now(cx))),
                        )
                        .child(
                            ghost_button("cancel-uninstall")
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.confirm_uninstall = false;
                                    this.delete_meetings = false;
                                    cx.notify();
                                })),
                        ),
                );
        } else {
            panel = panel.child(
                div()
                    .h_flex()
                    .justify_end()
                    .w_full()
                    .child(
                        Button::new("uninstall")
                            .danger()
                            .outline()
                            .compact()
                            .label("Uninstall Tenca…")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_uninstall = true;
                                this.delete_meetings = false;
                                cx.notify();
                            })),
                    ),
            );
        }
        panel
    }
}
