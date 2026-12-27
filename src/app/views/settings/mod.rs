use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;
use tenca::tr;

pub(crate) mod app;
pub(crate) mod local_engine;
pub(crate) mod recordings;
pub(crate) mod summary;
pub(crate) mod transcription;
pub(crate) mod widgets;

impl Tenca {
    pub(crate) fn settings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let wide = window.viewport_size().width >= px(1120.);
        let section = self.settings_section;
        let content: AnyElement = match section {
            SettingsSection::Transcription => self.settings_transcription(cx),
            SettingsSection::Summary => self.settings_summary(cx),
            SettingsSection::Recordings => self.settings_recordings(cx),
            SettingsSection::App => self.settings_app(cx),
        };
        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading(
                IconName::Settings,
                tr!("Settings"),
                tr!("Configure how Tenca transcribes, summarizes and stores meetings."),
                div(),
                cx,
            ))
            .child(divider(cx));
        let section_heading =
            settings_section_header(section.icon(), section.label(), section.intro(), cx);

        let body = if wide {
            let nav = div()
                .v_flex()
                .gap_1()
                .w(px(216.))
                .flex_shrink_0()
                .pt(px(2.))
                .children(SettingsSection::ALL.into_iter().map(|target| {
                    let active = section == target;
                    let active_bg = cx.theme().primary.opacity(0.08);
                    let base_bg = cx.theme().background;
                    let primary = cx.theme().primary;
                    let foreground = cx.theme().foreground;
                    let muted = cx.theme().muted_foreground;
                    Button::new(format!("settings-nav-{}", target.slug()))
                        .ghost()
                        .w_full()
                        .h(px(56.))
                        .px_2()
                        .selected(active)
                        .toggled(active)
                        .bg(if active { active_bg } else { base_bg })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings_section = target;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_3()
                                .w_full()
                                .min_w_0()
                                .child(
                                    Icon::new(target.icon())
                                        .text_color(if active { primary } else { muted }),
                                )
                                .child(
                                    div()
                                        .v_flex()
                                        .gap_1()
                                        .min_w_0()
                                        .flex_1()
                                        .child(
                                            Label::new(target.label())
                                                .text_sm()
                                                .font_weight(if active {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(foreground),
                                        )
                                        .child(
                                            Label::new(target.description())
                                                .text_xs()
                                                .text_color(muted),
                                        ),
                                ),
                        )
                }));
            div()
                .h_flex()
                .items_start()
                .gap_6()
                .w_full()
                .flex_1()
                .min_h_0()
                .child(nav)
                .child(
                    div()
                        .id("settings-scroll")
                        .accessibility_id("settings-scroll")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .v_flex()
                        .gap_5()
                        .w_full()
                        .pb(px(28.))
                        .child(section_heading)
                        .child(content),
                )
        } else {
            let tabs = div()
                .h_flex()
                .items_center()
                .gap_1()
                .w_full()
                .children(SettingsSection::ALL.into_iter().map(|target| {
                    let active = section == target;
                    let active_bg = cx.theme().primary.opacity(0.08);
                    let base_bg = cx.theme().background;
                    let primary = cx.theme().primary;
                    let foreground = cx.theme().foreground;
                    let muted = cx.theme().muted_foreground;
                    Button::new(format!("settings-tab-{}", target.slug()))
                        .ghost()
                        .h(px(34.))
                        .px_3()
                        .selected(active)
                        .toggled(active)
                        .bg(if active { active_bg } else { base_bg })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.settings_section = target;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Icon::new(target.icon())
                                        .text_color(if active { primary } else { muted }),
                                )
                                .child(
                                    Label::new(target.label())
                                        .text_sm()
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(foreground),
                                ),
                        )
                }));
            div()
                .v_flex()
                .gap_4()
                .w_full()
                .flex_1()
                .min_h_0()
                .child(tabs)
                .child(
                    div()
                        .id("settings-scroll")
                        .accessibility_id("settings-scroll")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .v_flex()
                        .gap_5()
                        .w_full()
                        .pt(px(4.))
                        .pb(px(28.))
                        .child(section_heading)
                        .child(content),
                )
        };

        centered(
            column(if wide { 1000. } else { 760. })
                .children(self.recording_banner(cx))
                .children(self.notice_view(cx))
                .child(top)
                .child(body),
        )
    }
}
