use crate::app::prelude::*;
use crate::app::views::*;
use crate::app::*;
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
            .w(if collapsed { px(64.) } else { px(264.) })
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .bg(cx.theme().sidebar)
            .px(if collapsed { px(2.) } else { px(12.) })
            .pt(if collapsed { px(3.) } else { px(16.) })
            .pb(if collapsed { px(3.) } else { px(12.) })
            .overflow_hidden();

        let search_input = Input::new(&self.query)
            .w_full()
            .aria_label(tr!("Search meetings"))
            .cleanable(true)
            .rounded_md()
            .bg(cx.theme().popover)
            .border_color(cx.theme().input)
            .prefix(Icon::new(IconName::Search).size(px(14.)).text_color(muted));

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
                .tooltip(tr!(
                    "Search meetings ({shortcut})",
                    shortcut = shortcut_search
                ))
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
                .icon(IconName::Mic)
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
                .child(div().ml(px(-4.)).child(brand_mark()))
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
                .h(px(34.))
                .rounded_md()
                .font_weight(FontWeight::MEDIUM)
                .shadow_xs()
                .icon(IconName::Mic)
                .label(tr!("New meeting"))
                .tooltip(tr!("New meeting ({shortcut})", shortcut = shortcut_new))
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)));
            div()
                .v_flex()
                .gap_3()
                .w_full()
                .pb(px(12.))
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
                None,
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
            let mut library = div().v_flex().gap_1().w_full().pt(px(16.)).child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .w_full()
                    .px(px(9.))
                    .pb(px(5.))
                    .child(
                        Label::new(heading)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted),
                    )
                    .children(count_text.map(|text| Label::new(text).text_xs().text_color(muted))),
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
                for entry in entries.iter().take(5) {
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
                if searching && entries.len() > 5 {
                    let label = tr!("See all {count} results", count = entries.len());
                    library = library.child(
                        Button::new("sidebar-all-meetings")
                            .ghost()
                            .w_full()
                            .h(px(32.))
                            .px(px(9.))
                            .rounded_md()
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
        let settings_row = sidebar_nav_row(
            "settings",
            IconName::Settings,
            tr!("Settings"),
            settings_active,
            collapsed,
            settings_trailing,
            cx,
            settings_click,
        );
        let appearance_button =
            sidebar_appearance_button(self.config.ui.appearance, collapsed, cx);
        let footer = if collapsed {
            div()
                .v_flex()
                .items_center()
                .gap_1()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(border.opacity(0.8))
                .child(settings_row)
                .child(appearance_button)
        } else {
            div()
                .v_flex()
                .w_full()
                .pt_2()
                .border_t_1()
                .border_color(border.opacity(0.8))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .w_full()
                        .child(div().flex_1().min_w_0().child(settings_row))
                        .child(appearance_button),
                )
        };

        root.child(header)
            .child(body)
            .child(footer)
            .into_any_element()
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
    let accent = cx.theme().accent;
    let accent_foreground = cx.theme().accent_foreground;
    let foreground = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let label: SharedString = label.into();
    let mut button = Button::new(id)
        .ghost()
        .w_full()
        .h(px(34.))
        .px(px(9.))
        .rounded_md()
        .selected(active)
        .accessibility_label(label.clone())
        .on_click(on_click);
    if active {
        button = button.bg(accent);
    }
    if collapsed {
        button
            .tooltip(label)
            .child(
                Icon::new(icon)
                    .size(px(18.))
                    .text_color(if active { accent_foreground } else { muted }),
            )
    } else {
        button.child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .w_full()
                .min_w_0()
                .child(Icon::new(icon).size(px(18.)).text_color(if active {
                    accent_foreground
                } else {
                    muted
                }))
                .child(
                    Label::new(label)
                        .text_sm()
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            accent_foreground
                        } else {
                            foreground.opacity(0.9)
                        }),
                )
                .child(div().flex_1())
                .children(trailing),
        )
    }
}

fn sidebar_appearance_button(
    appearance: AppearanceMode,
    collapsed: bool,
    cx: &mut Context<Tenca>,
) -> Button {
    let (icon, label) = match appearance {
        AppearanceMode::System => (IconName::Monitor, tr!("System")),
        AppearanceMode::Dark => (IconName::Moon, tr!("Dark")),
        AppearanceMode::Light => (IconName::Sun, tr!("Light")),
    };
    let tooltip = tr!("Appearance: {mode}", mode = label.clone());
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let button = Button::new("appearance-toggle")
        .accessibility_id("appearance-toggle")
        .ghost()
        .h(px(34.))
        .rounded_md()
        .accessibility_label(tooltip.clone())
        .tooltip(tooltip)
        .on_click(cx.listener(|this, _, window, cx| this.cycle_appearance(window, cx)));
    if collapsed {
        button.w(px(34.)).child(
            Icon::new(icon)
                .size(px(18.))
                .text_color(muted),
        )
    } else {
        button.px(px(9.)).flex_shrink_0().child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).size(px(18.)).text_color(muted))
                .child(
                    Label::new(label)
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(foreground.opacity(0.9)),
                ),
        )
    }
}
