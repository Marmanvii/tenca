use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

const MEETINGS_PAGE_SIZE: usize = 10;

fn page_items(current: usize, total: usize) -> Vec<Option<usize>> {
    if total <= 7 {
        return (1..=total).map(Some).collect();
    }
    let mut items = vec![Some(1)];
    let start = current.saturating_sub(1).max(2);
    let end = (current + 1).min(total - 1);
    if start > 2 {
        items.push(None);
    }
    for page in start..=end {
        items.push(Some(page));
    }
    if end < total - 1 {
        items.push(None);
    }
    items.push(Some(total));
    items
}

fn filter_chip(
    filter: MeetingsFilter,
    label: String,
    count: usize,
    active: bool,
    cx: &mut Context<Tenca>,
) -> Button {
    let accent = cx.theme().accent;
    let accent_fg = cx.theme().accent_foreground;
    let muted = cx.theme().muted_foreground;
    let slug = match filter {
        MeetingsFilter::All => "all",
        MeetingsFilter::SummaryReady => "ready",
        MeetingsFilter::NoSummary => "none",
    };
    let mut button = ghost_button(format!("meetings-filter-{slug}"))
        .h(px(30.))
        .px(px(10.))
        .rounded(cx.theme().radius)
        .aria_selected(active)
        .accessibility_label(format!("{label} ({count})"))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.meetings_filter = filter;
            this.meetings_page = 1;
            cx.notify();
        }));
    if active {
        button = button.selected(true).bg(accent);
    }
    button.child(
        div()
            .h_flex()
            .items_center()
            .gap_1()
            .child(
                Label::new(label)
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if active { accent_fg } else { muted }),
            )
            .child(
                Label::new(count.to_string())
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(if active {
                        accent_fg.opacity(0.72)
                    } else {
                        muted.opacity(0.72)
                    }),
            ),
    )
}

fn pager_number(page: usize, active: bool, cx: &mut Context<Tenca>) -> Button {
    let accent = cx.theme().accent;
    let accent_fg = cx.theme().accent_foreground;
    let muted = cx.theme().muted_foreground;
    let mut button = ghost_button(format!("meetings-page-{page}"))
        .h(px(30.))
        .min_w(px(30.))
        .px(px(8.))
        .rounded(cx.theme().radius)
        .aria_selected(active)
        .accessibility_label(tr!("Page {page}", page = page))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.meetings_page = page;
            cx.notify();
        }));
    if active {
        button = button.selected(true).bg(accent);
    }
    button.child(
        Label::new(page.to_string())
            .text_xs()
            .font_family(cx.theme().mono_font_family.clone())
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(if active { accent_fg } else { muted }),
    )
}

impl Tenca {
    fn meetings_sort_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.meetings_sort;
        let label = match current {
            MeetingsSort::Newest => tr!("Newest first"),
            MeetingsSort::Oldest => tr!("Oldest first"),
        };
        let muted = cx.theme().muted_foreground;
        let weak = cx.weak_entity();
        ghost_button("meetings-sort-menu")
            .dropdown_caret(true)
            .accessibility_label(tr!("Sort meetings"))
            .tooltip(tr!("Sort meetings"))
            .child(Label::new(label).text_xs().text_color(muted))
            .dropdown_menu(move |mut menu, _, _| {
                for sort in [MeetingsSort::Newest, MeetingsSort::Oldest] {
                    let label = match sort {
                        MeetingsSort::Newest => tr!("Newest first"),
                        MeetingsSort::Oldest => tr!("Oldest first"),
                    };
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(sort == current)
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.meetings_sort = sort;
                                    this.meetings_page = 1;
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(crate) fn meetings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let searching = !self.search_query.trim().is_empty();
        let query = self.search_query.trim().to_string();
        let base = self.search_results.clone();
        let all_count = base.len();
        let ready_count = base.iter().filter(|entry| entry.has_summary).count();
        let no_summary_count = all_count - ready_count;
        let subtitle = if searching {
            match all_count {
                0 => tr!("No matches for \"{query}\"", query = query),
                1 => tr!("1 meeting matches \"{query}\"", query = query),
                n => tr!("{n} meetings match \"{query}\"", n = n, query = query),
            }
        } else {
            String::new()
        };

        let action = if self.handle.is_some() {
            Some(
                Button::new("to-live")
                    .outline()
                    .icon(IconName::Mic)
                    .label(tr!("Recording in progress"))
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
                    .label(tr!("Starting meeting"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.live = true;
                        cx.notify();
                    })),
            )
        } else if all_count > 0 || searching {
            let button = Button::new("new-meeting")
                .primary()
                .icon(IconName::Mic)
                .label(tr!("New meeting"));
            Some(button.on_click(cx.listener(|this, _, _, cx| this.start(cx))))
        } else {
            None
        };
        let actions = div()
            .h_flex()
            .items_center()
            .gap_2()
            .children(searching.then(|| {
                ghost_button("clear-search")
                    .icon(IconName::X)
                    .label(tr!("Clear search"))
                    .on_click(cx.listener(|this, _, window, cx| this.clear_search(window, cx)))
            }))
            .children(action);

        let toolbar = (all_count > 0).then(|| {
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap_4()
                .w_full()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .child(filter_chip(
                            MeetingsFilter::All,
                            tr!("All"),
                            all_count,
                            self.meetings_filter == MeetingsFilter::All,
                            cx,
                        ))
                        .child(filter_chip(
                            MeetingsFilter::SummaryReady,
                            tr!("Summary ready"),
                            ready_count,
                            self.meetings_filter == MeetingsFilter::SummaryReady,
                            cx,
                        ))
                        .child(filter_chip(
                            MeetingsFilter::NoSummary,
                            tr!("No summary"),
                            no_summary_count,
                            self.meetings_filter == MeetingsFilter::NoSummary,
                            cx,
                        )),
                )
                .child(self.meetings_sort_button(cx))
        });

        let mut entries: Vec<session::Entry> = base
            .iter()
            .filter(|entry| match self.meetings_filter {
                MeetingsFilter::All => true,
                MeetingsFilter::SummaryReady => entry.has_summary,
                MeetingsFilter::NoSummary => !entry.has_summary,
            })
            .cloned()
            .collect();
        match self.meetings_sort {
            MeetingsSort::Newest => entries.sort_by(|a, b| b.name.cmp(&a.name)),
            MeetingsSort::Oldest => entries.sort_by(|a, b| a.name.cmp(&b.name)),
        }
        let total = entries.len();
        let page_count = ((total + MEETINGS_PAGE_SIZE - 1) / MEETINGS_PAGE_SIZE).max(1);
        let page = self.meetings_page.clamp(1, page_count);
        self.meetings_page = page;
        let start = (page - 1) * MEETINGS_PAGE_SIZE;
        let end = (start + MEETINGS_PAGE_SIZE).min(total);
        let page_entries = &entries[start..end];

        let body = if base.is_empty() {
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
                            Label::new(tr!("No meetings match \"{query}\"", query = query))
                                .text_xl()
                                .line_height(rems(1.75))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            div().max_w(px(360.)).child(
                                Label::new(tr!("Search checks meeting titles, transcripts, notes and summaries."))
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .text_center(),
                            ),
                        )
                        .child(
                            Button::new("clear-search-empty")
                                .outline()
                                .icon(IconName::X)
                                .label(tr!("Clear search"))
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
                        .py(px(48.))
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
                            Label::new(tr!("No meetings yet"))
                                .text_xl()
                                .line_height(rems(1.75))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            div().max_w(px(360.)).child(
                                Label::new(tr!("Press New meeting and Tenca writes the transcript to a markdown file in Documents."))
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .text_center(),
                            ),
                        )
                        .child(
                            Button::new("empty-new-meeting")
                                .primary()
                                .icon(IconName::Mic)
                                .label(tr!("New meeting"))
                                .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                        ),
                )
            }
        } else if entries.is_empty() {
            let message = match self.meetings_filter {
                MeetingsFilter::SummaryReady => tr!("No meetings with a summary"),
                MeetingsFilter::NoSummary => tr!("No meetings without a summary"),
                MeetingsFilter::All => tr!("No meetings yet"),
            };
            card(cx).child(
                div()
                    .v_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .px_6()
                    .py(px(48.))
                    .child(
                        Label::new(message)
                            .text_xl()
                            .line_height(rems(1.75))
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
        } else {
            let border = cx.theme().border;
            let muted = cx.theme().muted_foreground;
            let ink = cx.theme().foreground;
            let primary = cx.theme().primary;
            let sidebar_width = if self.config.ui.sidebar_collapsed {
                64.
            } else {
                272.
            };
            let card_width =
                ((window.viewport_size().width - px(sidebar_width)).max(px(0.)).min(px(800.)))
                    - px(76.);
            let show_detail_columns = card_width >= px(640.);
            let header = div()
                .h_flex()
                .items_center()
                .gap(px(16.))
                .w_full()
                .h(px(38.))
                .px(px(16.))
                .border_b_1()
                .border_color(border)
                .bg(cx.theme().background)
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(tr!("Meeting").to_uppercase())
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted),
                    ),
                )
                .child(
                    div().w(px(126.)).flex_shrink_0().child(
                        Label::new(tr!("Date").to_uppercase())
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted),
                    ),
                )
                .children(show_detail_columns.then(|| {
                    div()
                        .w(px(82.))
                        .flex_shrink_0()
                        .h_flex()
                        .justify_end()
                        .child(
                            Label::new(tr!("Length").to_uppercase())
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted),
                        )
                }))
                .children(show_detail_columns.then(|| {
                    div()
                        .w(px(76.))
                        .flex_shrink_0()
                        .h_flex()
                        .justify_end()
                        .child(
                            Label::new(tr!("Lines").to_uppercase())
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted),
                        )
                }))
                .child(
                    div().w(px(132.)).flex_shrink_0().child(
                        Label::new(tr!("Summary").to_uppercase())
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(muted),
                    ),
                );

            let mut list = div().id("meetings-list").v_flex().w_full();
            for (index, entry) in page_entries.iter().enumerate() {
                let path = entry.path.clone();
                let delete_disabled = self.summary_target.as_deref() == Some(path.as_path());
                let focus = window
                    .use_keyed_state(format!("meeting-row-focus-{}", entry.name), cx, |_, cx| {
                        cx.focus_handle()
                    })
                    .read(cx)
                    .clone();
                let mut row = div()
                    .id(format!("meeting-row-{}", entry.name))
                    .h_flex()
                    .items_center()
                    .gap(px(16.))
                    .w_full()
                    .h(px(56.))
                    .px(px(16.))
                    .cursor_pointer()
                    .track_focus(&focus)
                    .tab_index(0)
                    .focus_visible(|style| style.bg(cx.theme().muted.opacity(0.6)))
                    .hover(|style| style.bg(cx.theme().list_hover))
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
                if index + 1 < page_entries.len() {
                    row = row.border_b_1().border_color(border);
                }
                let duration = entry.duration_secs.map(|seconds| {
                    let minutes = ((seconds + 30) / 60).max(1);
                    tr!("{n} min", n = minutes)
                });
                let duration_color = if duration.is_some() { ink } else { muted };
                let duration_text = duration.unwrap_or_else(|| tr!("No audio"));
                let summary_cell = if entry.has_summary {
                    div()
                        .h_flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            Icon::new(IconName::Check)
                                .size(px(12.))
                                .text_color(primary),
                        )
                        .child(
                            Label::new(tr!("Summary ready"))
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(primary),
                        )
                } else {
                    div().h_flex().items_center().child(
                        Label::new(tr!("No summary"))
                            .text_xs()
                            .text_color(muted),
                    )
                };
                list = list.child(
                    row.child(
                        div().flex_1().min_w_0().child(
                            Label::new(title_of(entry))
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate(),
                        ),
                    )
                    .child(
                        div().w(px(126.)).flex_shrink_0().child(
                            Label::new(when(&entry.name))
                                .text_xs()
                                .text_color(muted)
                                .truncate(),
                        ),
                    )
                    .children(show_detail_columns.then(|| {
                        div()
                            .w(px(82.))
                            .flex_shrink_0()
                            .h_flex()
                            .justify_end()
                            .child(
                                Label::new(duration_text)
                                    .text_xs()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_color(duration_color),
                            )
                    }))
                    .children(show_detail_columns.then(|| {
                        div()
                            .w(px(76.))
                            .flex_shrink_0()
                            .h_flex()
                            .justify_end()
                            .child(
                                Label::new(entry.transcript_lines.to_string())
                                    .text_xs()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_color(if entry.transcript_lines > 0 { ink } else { muted }),
                            )
                    }))
                    .child(div().w(px(132.)).flex_shrink_0().child(summary_cell)),
                );
            }

            let first = start + 1;
            let pager_info = tr!(
                "Showing {start}–{end} of {total} · {per_page} per page",
                start = first,
                end = end,
                total = total,
                per_page = MEETINGS_PAGE_SIZE
            );
            let mut controls = h_flex().items_center().gap_1();
            controls = controls.child(
                ghost_button("meetings-prev-page")
                    .h(px(30.))
                    .w(px(30.))
                    .px(px(0.))
                    .rounded(cx.theme().radius)
                    .icon(IconName::ChevronLeft)
                    .disabled(page <= 1)
                    .accessibility_label(tr!("Previous page"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.meetings_page > 1 {
                            this.meetings_page -= 1;
                            cx.notify();
                        }
                    })),
            );
            for item in page_items(page, page_count) {
                match item {
                    Some(number) => {
                        controls = controls.child(pager_number(
                            number,
                            number == page,
                            cx,
                        ));
                    }
                    None => {
                        controls = controls.child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_center()
                                .w(px(18.))
                                .h(px(30.))
                                .child(Label::new("…").text_xs().text_color(muted)),
                        );
                    }
                }
            }
            controls = controls.child(
                ghost_button("meetings-next-page")
                    .h(px(30.))
                    .w(px(30.))
                    .px(px(0.))
                    .rounded(cx.theme().radius)
                    .icon(IconName::ChevronRight)
                    .disabled(page >= page_count)
                    .accessibility_label(tr!("Next page"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.meetings_page < page_count {
                            this.meetings_page += 1;
                            cx.notify();
                        }
                    })),
            );
            let pager = div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap_3()
                .w_full()
                .h(px(54.))
                .px(px(16.))
                .border_t_1()
                .border_color(border)
                .child(Label::new(pager_info).text_xs().text_color(muted))
                .child(controls);

            card(cx)
                .child(header)
                .child(list)
                .child(pager)
        };

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading(
                IconName::Inbox,
                tr!("Meetings"),
                subtitle,
                actions,
                cx,
            ))
            .children(toolbar);

        centered(
            column(800.)
                .children(self.recording_banner(cx))
                .child(top)
                .child(
                    div()
                        .id("meetings-scroll")
                        .accessibility_id("meetings-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scrollbar()
                        .pb(px(24.))
                        .child(body),
                ),
        )
    }
}
