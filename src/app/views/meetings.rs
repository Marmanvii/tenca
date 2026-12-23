use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;

impl Tenca {
    pub(crate) fn meetings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let searching = !self.search_query.trim().is_empty();
        let query = self.search_query.trim().to_string();
        let entries = self.search_results.clone();
        let count = entries.len();
        let subtitle = if searching {
            match count {
                0 => format!("No matches for “{query}”"),
                1 => format!("1 meeting matches “{query}”"),
                n => format!("{n} meetings match “{query}”"),
            }
        } else {
            match count {
                0 => "No meetings yet".to_string(),
                1 => "1 meeting".to_string(),
                n => format!("{n} meetings"),
            }
        };

        let action = if self.handle.is_some() {
            Some(
                Button::new("to-live")
                    .outline()
                    .icon(IconName::Mic)
                    .label("Recording in progress")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.live = true;
                        cx.notify();
                    })),
            )
        } else if self.checking {
            Some(
                Button::new("to-live")
                    .outline()
                    .icon(IconName::LoaderCircle)
                    .label("Starting meeting")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.live = true;
                        cx.notify();
                    })),
            )
        } else if !entries.is_empty() || searching {
            Some(
                Button::new("new-meeting")
                    .primary()
                    .icon(IconName::Mic)
                    .label("New meeting")
                    .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
            )
        } else {
            None
        };
        let actions = div()
            .h_flex()
            .items_center()
            .gap_2()
            .children(searching.then(|| {
                Button::new("clear-search")
                    .ghost()
                    .compact()
                    .icon(IconName::X)
                    .label("Clear search")
                    .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx)))
            }))
            .children(action);

        let body = if entries.is_empty() {
            if searching {
                card(cx).child(
                    div()
                        .v_flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .px_6()
                        .py(px(48.))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_center()
                                .size(px(44.))
                                .rounded_lg()
                                .bg(cx.theme().muted)
                                .child(
                                    Icon::new(IconName::Search)
                                        .size(px(20.))
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .child(
                            Label::new(format!("No meetings match “{query}”"))
                                .text_2xl()
                                .line_height(rems(2.1))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            div().max_w(px(360.)).child(
                                Label::new("Search checks meeting titles, transcripts, notes and summaries.")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .text_center(),
                            ),
                        )
                        .child(
                            Button::new("clear-search-empty")
                                .outline()
                                .icon(IconName::X)
                                .label("Clear search")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.clear_search(window, cx)
                                })),
                        ),
                )
            } else {
                card(cx).child(
                    div()
                        .v_flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .px_6()
                        .py(px(56.))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_center()
                                .w(px(44.))
                                .h(px(44.))
                                .rounded_lg()
                                .bg(cx.theme().muted)
                                .child(
                                    Icon::new(IconName::Mic)
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .child(
                            Label::new("No meetings yet")
                                .text_2xl()
                                .line_height(rems(2.1))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            div().max_w(px(360.)).child(
                                Label::new("Press New meeting and Tenca writes the transcript to a markdown file in Documents.")
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .text_center(),
                            ),
                        )
                        .child(
                            Button::new("empty-new-meeting")
                                .primary()
                                .icon(IconName::Mic)
                                .label("New meeting")
                                .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                        ),
                )
            }
        } else {
            let mut list = div().id("meetings-list").v_flex().w_full();
            for (index, entry) in entries.iter().enumerate() {
                let path = entry.path.clone();
                let delete_disabled = self.summary_target.as_deref() == Some(path.as_path());
                let focus = window
                    .use_keyed_state(
                        format!("meeting-row-focus-{}", entry.name),
                        cx,
                        |_, cx| cx.focus_handle(),
                    )
                    .read(cx)
                    .clone();
                let mut row = div()
                    .id(format!("meeting-row-{}", entry.name))
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .px_4()
                    .py_3()
                    .cursor_pointer()
                    .track_focus(&focus)
                    .tab_index(0)
                    .focus_visible(|style| style.bg(cx.theme().muted.opacity(0.6)))
                    .hover(|style| style.bg(cx.theme().muted))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(entry) = this
                            .sessions
                            .iter()
                            .find(|candidate| candidate.path == path)
                            .cloned()
                        {
                            this.open(entry, window, cx);
                        }
                    }))
                    .context_menu(meeting_context_menu(
                        entry.clone(),
                        delete_disabled,
                        cx.entity().downgrade(),
                    ));
                if index > 0 {
                    row = row.border_t_1().border_color(cx.theme().border);
                }
                list = list.child(
                    row.child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_center()
                            .w(px(32.))
                            .h(px(32.))
                            .rounded_md()
                            .bg(cx.theme().muted)
                            .child(
                                Icon::new(IconName::FileText)
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.))
                            .flex_1()
                            .min_w_0()
                            .child(
                                Label::new(title_of(entry))
                                    .text_base()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new(when(&entry.name))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .text_color(cx.theme().muted_foreground),
                    ),
                );
            }
            card(cx).child(list)
        };

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading(
                IconName::Inbox,
                "Meetings",
                subtitle,
                actions,
                cx,
            ))
            .child(divider(cx));

        centered(
            column(760.)
                .children(self.recording_banner(cx))
                .children(self.notice_view(cx))
                .child(top)
                .child(body),
        )
    }
}
