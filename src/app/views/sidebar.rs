use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;
use tenca::tr;

pub(crate) struct SidebarCache {
    tenca: WeakEntity<Tenca>,
    signature: Option<u64>,
}

impl SidebarCache {
    pub(crate) fn new(tenca: WeakEntity<Tenca>) -> Self {
        Self {
            tenca,
            signature: None,
        }
    }

    pub(crate) fn sync(&mut self, signature: u64) -> bool {
        if self.signature == Some(signature) {
            return false;
        }
        self.signature = Some(signature);
        true
    }
}

impl Render for SidebarCache {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.tenca
            .update(cx, |tenca, cx| tenca.sidebar(window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl Tenca {
    pub(crate) fn sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let collapsed = self.config.ui.sidebar_collapsed;
        let route = self.route.clone();
        let searching = !self.search_query.trim().is_empty();
        let muted = cx.theme().muted_foreground;
        let foreground = cx.theme().foreground;
        let border = cx.theme().border;
        let shortcut_new = if platform::MACOS { "⌘N" } else { "Ctrl N" };
        let shortcut_search = if platform::MACOS { "⌘K" } else { "Ctrl K" };
        let shortcut_settings = if platform::MACOS { "⌘," } else { "Ctrl ," };

        let root = div()
            .id("sidebar")
            .v_flex()
            .w(if collapsed { px(64.) } else { px(272.) })
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .bg(cx.theme().sidebar)
            .px(if collapsed { px(2.) } else { px(4.) })
            .py(if collapsed { px(3.) } else { px(4.) })
            .overflow_hidden();

        let search_input = Input::new(&self.query)
            .w_full()
            .aria_label(tr!("Search meetings"))
            .cleanable(true)
            .rounded_lg()
            .bg(cx.theme().popover)
            .border_color(cx.theme().input)
            .prefix(
                Icon::new(IconName::Search)
                    .size(px(14.))
                    .text_color(muted),
            );

        let header = if collapsed {
            let toggle = Button::new("sidebar-toggle")
                .ghost()
                .compact()
                .icon(IconName::PanelLeftOpen)
                .tooltip(tr!("Show sidebar"))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)));
            let search_button = Button::new("sidebar-search")
                .ghost()
                .compact()
                .icon(IconName::Search)
                .tooltip(tr!("Search meetings ({shortcut})", shortcut = shortcut_search))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.config.ui.sidebar_collapsed = false;
                    this.config.save();
                    let handle = this.query.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                    cx.notify();
                }));
            let new_meeting = Button::new("new-meeting-sidebar")
                .primary()
                .w_full()
                .h(px(32.))
                .icon(IconName::Plus)
                .tooltip(tr!("New meeting ({shortcut})", shortcut = shortcut_new))
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)));
            div()
                .v_flex()
                .items_center()
                .gap_2()
                .w_full()
                .child(brand_mark())
                .child(toggle)
                .child(search_button)
                .child(new_meeting)
        } else {
            let toggle = Button::new("sidebar-toggle")
                .ghost()
                .compact()
                .icon(IconName::PanelLeftClose)
                .tooltip(tr!("Hide sidebar"))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)));
            let brand = div()
                .h_flex()
                .items_center()
                .gap_2()
                .w_full()
                .child(brand_mark())
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new("Tenca")
                            .text_xl()
                            .line_height(rems(1.3))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(foreground)
                            .truncate(),
                    ),
                )
                .child(toggle);
            let new_meeting = Button::new("new-meeting-sidebar")
                .primary()
                .w_full()
                .h(px(36.))
                .rounded_lg()
                .font_weight(FontWeight::MEDIUM)
                .shadow_xs()
                .icon(IconName::Plus)
                .label(tr!("New meeting"))
                .tooltip(tr!("New meeting ({shortcut})", shortcut = shortcut_new))
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)));
            div()
                .v_flex()
                .gap(px(10.))
                .w_full()
                .px(px(1.))
                .pt(px(1.))
                .pb(px(16.))
                .child(brand)
                .child(search_input)
                .child(new_meeting)
        };

        let mut nav_rows: Vec<AnyElement> = Vec::new();
        if self.handle.is_some() || self.checking || self.live {
            let live_label = if self.finishing.is_some() {
                tr!("Finishing")
            } else if self.handle.is_some() || !self.checking {
                tr!("Live")
            } else {
                tr!("Starting")
            };
            let live_active = self.live;
            let dot = if !collapsed && self.handle.is_some() && self.finishing.is_none() {
                Some(
                    div()
                        .w(px(8.))
                        .h(px(8.))
                        .rounded_full()
                        .bg(cx.theme().danger)
                        .into_any_element(),
                )
            } else {
                None
            };
            let click = cx.listener(|this, _, _, cx| {
                this.live = true;
                cx.notify();
            });
            nav_rows.push(
                sidebar_nav_row(
                    "live",
                    IconName::Mic,
                    live_label,
                    live_active,
                    collapsed,
                    dot,
                    cx,
                    click,
                )
                .into_any_element(),
            );
        }
        let meetings_active = !self.live && route == Route::Meetings;
        let meeting_count = self.sessions.len();
        let meetings_changed = self.count_changed("meetings", meeting_count);
        let count_badge = if !collapsed && meeting_count > 0 {
            let text = meeting_count.to_string();
            Some(if meetings_changed {
                count_pulse(format!("meetings-count-{meeting_count}"), text, cx).into_any_element()
            } else {
                count_label(text, cx).into_any_element()
            })
        } else {
            None
        };
        let meetings_click = cx.listener(|this, _, _, cx| {
            if this.finishing.is_some() {
                this.live = true;
                cx.notify();
                return;
            }
            this.stop_playback();
            this.route = Route::Meetings;
            this.live = false;
            cx.notify();
        });
        nav_rows.push(
            sidebar_nav_row(
                "meetings",
                IconName::Inbox,
                tr!("Meetings"),
                meetings_active,
                collapsed,
                count_badge,
                cx,
                meetings_click,
            )
            .into_any_element(),
        );

        let mut body = div()
            .id("sidebar-scroll")
            .v_flex()
            .gap_1()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(div().v_flex().gap_1().w_full().children(nav_rows));

        if !collapsed {
            let entries: Vec<session::Entry> = if searching {
                self.search_results.clone()
            } else {
                self.sessions.clone()
            };
            let heading = if searching {
                tr!("Search results")
            } else {
                tr!("Recent")
            };
            let count_text = searching.then(|| tr!("{count} found", count = entries.len()));
            let mut library = div()
                .v_flex()
                .gap_1()
                .w_full()
                .pt(px(10.))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .px_2()
                        .pb(px(2.))
                        .child(
                            Label::new(heading)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted),
                        )
                        .children(count_text.map(|text| {
                            Label::new(text)
                                .text_xs()
                                .text_color(muted)
                        })),
                );

            if searching && entries.is_empty() {
                library = library.child(
                    div()
                        .v_flex()
                        .gap_1()
                        .w_full()
                        .mx(px(2.))
                        .px_3()
                        .py_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(border.opacity(0.7))
                        .bg(cx.theme().background.opacity(0.55))
                        .child(
                            Label::new(tr!("No matches"))
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(
                            Label::new(tr!(
                                "Nothing matches \"{query}\" in meeting titles or transcripts.",
                                query = self.search_query.trim()
                            ))
                            .text_xs()
                            .text_color(muted),
                        ),
                );
            } else {
                for entry in entries.iter().take(6) {
                    let path = entry.path.clone();
                    let active = !self.live && route == Route::Meeting(path.clone());
                    let open_entry = entry.clone();
                    let delete_disabled = self.summary_target.as_deref() == Some(path.as_path());
                    let row = sidebar_library_row(
                        entry,
                        active,
                        cx,
                        cx.listener(move |this, _, window, cx| {
                            this.open(open_entry.clone(), window, cx);
                        }),
                    )
                    .context_menu(meeting_context_menu(
                        entry.clone(),
                        delete_disabled,
                        cx.entity().downgrade(),
                    ));
                    library = library.child(row);
                }
                if entries.len() > 6 {
                    let label = if searching {
                        tr!("See all {count} results", count = entries.len())
                    } else {
                        tr!("All meetings")
                    };
                    library = library.child(
                        Button::new("sidebar-all-meetings")
                            .ghost()
                            .w_full()
                            .h(px(32.))
                            .px_2()
                            .rounded_lg()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.finishing.is_some() {
                                    this.live = true;
                                    cx.notify();
                                    return;
                                }
                                this.stop_playback();
                                this.route = Route::Meetings;
                                this.live = false;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .w_full()
                                    .gap_2()
                                    .child(
                                        Label::new(label)
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(muted),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        Icon::new(IconName::ArrowRight)
                                            .size(px(14.))
                                            .text_color(muted),
                                    ),
                            ),
                    );
                }
            }
            body = body.child(library);
        }

        let settings_active = !self.live && route == Route::Settings;
        let settings_trailing = (!collapsed).then(|| {
            Label::new(shortcut_settings)
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .into_any_element()
        });
        let settings_click = cx.listener(|this, _, _, cx| {
            if this.finishing.is_some() {
                this.live = true;
                cx.notify();
                return;
            }
            this.stop_playback();
            this.route = Route::Settings;
            this.live = false;
            cx.notify();
        });
        let footer = div()
            .v_flex()
            .w_full()
            .pt_2()
            .border_t_1()
            .border_color(border.opacity(0.8))
            .child(sidebar_nav_row(
                "settings",
                IconName::Settings,
                tr!("Settings"),
                settings_active,
                collapsed,
                settings_trailing,
                cx,
                settings_click,
            ));

        root.child(header).child(body).child(footer).into_any_element()
    }
}

pub(crate) fn sidebar_nav_row(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    active: bool,
    collapsed: bool,
    trailing: Option<AnyElement>,
    cx: &mut Context<Tenca>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let primary = cx.theme().primary;
    let foreground = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let label: SharedString = label.into();
    let mut button = Button::new(id)
        .ghost()
        .w_full()
        .h(px(38.))
        .px_2()
        .rounded_lg()
        .selected(active)
        .accessibility_label(label.clone())
        .on_click(on_click);
    if active {
        button = button.bg(primary.opacity(0.09));
    }
    if collapsed {
        button.tooltip(label).child(
            Icon::new(icon)
                .size(px(18.))
                .text_color(if active { primary } else { muted }),
        )
    } else {
        button.child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .w_full()
                .min_w_0()
                .child(
                    Icon::new(icon)
                        .size(px(18.))
                        .text_color(if active { primary } else { muted }),
                )
                .child(
                    Label::new(label)
                        .text_sm()
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            foreground
                        } else {
                            foreground.opacity(0.9)
                        }),
                )
                .child(div().flex_1())
                .children(trailing),
        )
    }
}
