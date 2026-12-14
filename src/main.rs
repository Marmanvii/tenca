extern crate gpui_kit as gpui;

use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarCollapsible, SidebarFooter, SidebarItem, SidebarMenu, SidebarMenuItem,
    SidebarToggleButton,
};
use gpui_kit::component::tab::{Tab as UiTab, TabBar};
use gpui_kit::component::TitleBar;
use gpui_kit::component::*;
use gpui_kit::*;
use meetlog::config::Config;
use meetlog::meeting::{self, Meeting};
use meetlog::preflight;
use meetlog::session::{self, Session};
use meetlog::stream::{self, Handle, Line};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq)]
enum Route {
    Meetings,
    Meeting(PathBuf),
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Transcript,
    Notes,
    Summary,
}

#[derive(Clone, Copy, PartialEq)]
enum NoticeKind {
    Info,
    Error,
}

struct Notice {
    kind: NoticeKind,
    message: String,
    fix: Option<&'static str>,
}

impl Notice {
    fn info(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Info,
            message: message.into(),
            fix: None,
        }
    }

    fn error(message: impl Into<String>, fix: Option<&'static str>) -> Self {
        Self {
            kind: NoticeKind::Error,
            message: message.into(),
            fix,
        }
    }
}

struct Open {
    meeting: Meeting,
}

struct Meetlog {
    config: Config,
    endpoint: Entity<InputState>,
    query: Entity<InputState>,
    title_input: Option<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    notice: Option<Notice>,
    level: f32,
    lines: Vec<Line>,
    handle: Option<Handle>,
    session: Option<Session>,
    sessions: Vec<session::Entry>,
    viewing: Option<Open>,
    route: Route,
    live: bool,
    started: Option<Instant>,
    tab: Tab,
    renaming: bool,
}

fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

fn when(name: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let parts: Vec<&str> = name.split('-').collect();
    if parts.len() >= 4 {
        let month = parts[1].parse::<usize>().ok().and_then(|m| MONTHS.get(m.wrapping_sub(1)));
        let time = parts[3];
        if let (Some(month), true) = (month, time.len() >= 4) {
            return format!("{month} {}, {}:{}", parts[2], &time[0..2], &time[2..4]);
        }
    }
    name.to_string()
}

fn title_of(entry: &session::Entry) -> String {
    if entry.title.is_empty() {
        entry.name.clone()
    } else {
        entry.title.clone()
    }
}

fn level_bar(level: f32, cx: &mut Context<Meetlog>) -> impl IntoElement {
    let width = 140.;
    div()
        .w(px(width))
        .h(px(6.))
        .rounded_full()
        .bg(cx.theme().muted)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(cx.theme().primary)
                .w(px(width * level.clamp(0.0, 1.0))),
        )
}

impl Meetlog {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = Config::load();
        let endpoint = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.base_url.clone())
                .placeholder("http://127.0.0.1:8477/v1")
        });
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let subscriptions = vec![
            cx.subscribe_in(&query, window, {
                let query = query.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        let text = query.read(cx).value().to_string();
                        this.sessions = session::search(&text);
                        cx.notify();
                    }
                }
            }),
            cx.subscribe_in(&endpoint, window, {
                let endpoint = endpoint.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.base_url = endpoint.read(cx).value().to_string();
                        this.config.save();
                    }
                }
            }),
        ];
        let mut this = Self {
            config,
            endpoint,
            query,
            title_input: None,
            subscriptions,
            notice: None,
            level: 0.0,
            lines: Vec::new(),
            handle: None,
            session: None,
            sessions: session::list(),
            viewing: None,
            route: Route::Meetings,
            live: false,
            started: None,
            tab: Tab::Transcript,
            renaming: false,
        };
        match std::env::var("MEETLOG_VIEW").as_deref() {
            Ok("settings") => this.route = Route::Settings,
            Ok(view @ ("meeting" | "transcript" | "notes" | "summary")) => {
                if let Some(entry) = this.sessions.first().cloned() {
                    this.attach_title(&entry.path, title_of(&entry), window, cx);
                    this.viewing = Some(Open {
                        meeting: meeting::read(&entry.path).unwrap_or_default(),
                    });
                    this.tab = match view {
                        "notes" => Tab::Notes,
                        "summary" => Tab::Summary,
                        _ => Tab::Transcript,
                    };
                    this.route = Route::Meeting(entry.path);
                }
            }
            _ => {}
        }
        this
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.config.ui.sidebar_collapsed = !self.config.ui.sidebar_collapsed;
        self.config.save();
        cx.notify();
    }

    fn attach_title(
        &mut self,
        path: &Path,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let path = path.to_path_buf();
        let subscription =
            cx.subscribe_in(&input, window, move |this, _, event: &InputEvent, _window, cx| {
                if let InputEvent::Change = event {
                    let title = this
                        .title_input
                        .as_ref()
                        .map(|input| input.read(cx).value().to_string())
                        .unwrap_or_default();
                    if let Err(err) = session::set_title(&path, &title) {
                        eprintln!("title: {err:#}");
                    }
                    this.sessions = session::list();
                    cx.notify();
                }
            });
        self.subscriptions.push(subscription);
        self.title_input = Some(input);
    }

    fn open(&mut self, entry: session::Entry, window: &mut Window, cx: &mut Context<Self>) {
        let title = title_of(&entry);
        self.attach_title(&entry.path, title, window, cx);
        self.viewing = Some(Open {
            meeting: meeting::read(&entry.path).unwrap_or_default(),
        });
        self.tab = Tab::Transcript;
        self.renaming = false;
        self.route = Route::Meeting(entry.path);
        self.live = false;
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.handle.is_some() {
            self.live = true;
            cx.notify();
            return;
        }
        let base = self.config.base_url.clone();
        self.notice = Some(Notice::info(
            "Checking the endpoint, permissions and input…",
        ));
        cx.notify();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let report = cx
                    .background_executor()
                    .spawn(async move { preflight::run(&base) })
                    .await;
                this.update(&mut cx, |this, cx| {
                    if report.ok() {
                        this.begin(cx);
                    } else {
                        eprintln!("preflight: {}", report.summary());
                        this.notice = Some(Notice::error(report.summary(), report.fix()));
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        let (handle, lines) = match stream::start(self.config.base_url.clone()) {
            Ok(pair) => pair,
            Err(err) => {
                self.notice = Some(Notice::error(format!("Could not start: {err:#}"), None));
                cx.notify();
                return;
            }
        };
        let session = match Session::create() {
            Ok(session) => session,
            Err(err) => {
                self.notice = Some(Notice::error(
                    format!("Could not create the note: {err:#}"),
                    None,
                ));
                cx.notify();
                return;
            }
        };
        self.handle = Some(handle);
        self.meter(cx);
        self.notice = None;
        self.renaming = false;
        self.session = Some(session);
        self.lines.clear();
        self.viewing = None;
        self.title_input = None;
        self.live = true;
        self.started = Some(Instant::now());
        cx.notify();
        pump(lines, cx);
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.session.as_ref().map(|s| s.path().to_path_buf());
        if let Some(handle) = self.handle.take() {
            handle.stop();
        }
        self.session = None;
        self.sessions = session::list();
        self.notice = None;
        self.started = None;
        self.live = false;
        if let Some(path) = path {
            let meeting = meeting::read(&path).unwrap_or_default();
            let title = if meeting.title.is_empty() {
                path.file_stem()
                    .map(|stem| stem.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Meeting".to_string())
            } else {
                meeting.title.clone()
            };
            self.attach_title(&path, title, window, cx);
            self.route = Route::Meeting(path);
            self.viewing = Some(Open { meeting });
            self.tab = Tab::Summary;
            self.renaming = false;
        }
        cx.notify();
    }

    fn meter(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    let finished = this
                        .update(&mut cx, |this, cx| {
                            if this.handle.is_none() {
                                return true;
                            }
                            this.level = handle.level();
                            cx.notify();
                            false
                        })
                        .unwrap_or(true);
                    if finished {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn autostart(&mut self, cx: &mut Context<Self>) {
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

    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.config.ui.sidebar_collapsed;
        let route = self.route.clone();

        let mut header = div().v_flex().gap_2().px_3().py_2().child(
            div()
                .h_flex()
                .gap_2()
                .items_center()
                .child(
                    SidebarToggleButton::new()
                        .collapsed(collapsed)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                )
                .children((!collapsed).then(|| Label::new("Meetlog").text_lg())),
        );
        if !collapsed {
            header = header.child(Input::new(&self.query).cleanable(true));
        }

        let mut items = vec![SidebarMenuItem::new("New meeting")
            .id("new-meeting")
            .icon(IconName::Plus)
            .on_click(cx.listener(|this, _, _, cx| this.start(cx)))];
        if self.handle.is_some() {
            items.push(
                SidebarMenuItem::new("Live")
                    .id("live")
                    .icon(IconName::Mic)
                    .active(self.live)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.live = true;
                        cx.notify();
                    })),
            );
        }
        items.push(
            SidebarMenuItem::new("Meetings")
                .id("meetings")
                .icon(IconName::Inbox)
                .active(!self.live && route == Route::Meetings)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.route = Route::Meetings;
                    this.live = false;
                    cx.notify();
                })),
        );
        for entry in self.sessions.iter().take(6) {
            let path = entry.path.clone();
            let active = !self.live && route == Route::Meeting(path.clone());
            items.push(
                SidebarMenuItem::new(title_of(entry))
                    .id(format!("recent-{}", entry.name))
                    .icon(IconName::FileText)
                    .active(active)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(entry) = this
                            .sessions
                            .iter()
                            .find(|candidate| candidate.path == path)
                            .cloned()
                        {
                            this.open(entry, window, cx);
                        }
                    })),
            );
        }

        Sidebar::new("nav")
            .w(px(240.))
            .h_full()
            .collapsible(SidebarCollapsible::Icon)
            .collapsed(collapsed)
            .header(header)
            .child(SidebarMenu::new().children(items))
            .footer(
                SidebarFooter::new().collapsed(collapsed).child(
                    SidebarMenuItem::new("Settings")
                        .id("settings")
                        .icon(IconName::Settings)
                        .collapsed(collapsed)
                        .active(!self.live && route == Route::Settings)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.route = Route::Settings;
                            this.live = false;
                            cx.notify();
                        }))
                        .render("settings-footer", window, cx),
                ),
            )
    }

    fn notice_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        self.notice
            .as_ref()
            .map(|notice| notice_banner(notice, cx))
    }

    fn live_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let elapsed = self.started.map(|at| at.elapsed().as_secs_f64()).unwrap_or(0.0);
        let file = self
            .session
            .as_ref()
            .map(|session| format!("Writing {}", session.file_name()))
            .unwrap_or_default();

        let mut rows = div().v_flex().gap_0();
        if self.lines.is_empty() {
            rows = rows.child(
                Label::new("Listening for speech. The first line appears a second or two after someone starts talking.")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        for (index, line) in self.lines.iter().enumerate() {
            rows = rows.child(line_row(
                format!("live-line-{index}"),
                line.channel,
                line.at,
                &line.text,
                cx,
            ));
        }

        let stop = Button::new("stop")
            .danger()
            .icon(IconName::Square)
            .label("Stop")
            .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx)));

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading("Recording", file, stop, cx))
            .child(divider(cx));

        centered(
            column()
                .children(self.notice_view(cx))
                .child(top)
                .child(
                    div()
                        .h_flex()
                        .items_end()
                        .gap_6()
                        .w_full()
                        .child(
                            Label::new(clock(elapsed))
                                .text_3xl()
                                .font_family(cx.theme().mono_font_family.clone())
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap_2()
                                .pb(px(6.))
                                .child(
                                    Label::new("Microphone")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(level_bar(self.level, cx)),
                        ),
                )
                .child(
                    div()
                        .id("live-transcript")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .child(rows),
                ),
        )
    }

    fn meetings_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.sessions.len();
        let subtitle = match count {
            0 => "No recordings yet".to_string(),
            1 => "1 recording".to_string(),
            n => format!("{n} recordings"),
        };

        let action = if self.handle.is_some() {
            Button::new("to-live")
                .outline()
                .icon(IconName::Mic)
                .label("Recording in progress")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.live = true;
                    cx.notify();
                }))
        } else {
            Button::new("new-meeting")
                .primary()
                .icon(IconName::Mic)
                .label("New meeting")
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)))
        };

        let body = if self.sessions.is_empty() {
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
                        Label::new("No recordings yet")
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        div().max_w(px(360.)).child(
                            Label::new("Press New meeting and Meetlog writes the transcript to a markdown file in Documents.")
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
        } else {
            let mut list = div().id("meetings-list").v_flex().w_full();
            for (index, entry) in self.sessions.iter().enumerate() {
                let path = entry.path.clone();
                let mut row = div()
                    .id(format!("meeting-row-{}", entry.name))
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .px_4()
                    .py_3()
                    .cursor_pointer()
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
                    }));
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
            card(cx).overflow_hidden().child(list)
        };

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading("Meetings", subtitle, action, cx))
            .child(divider(cx));

        centered(
            column()
                .children(self.notice_view(cx))
                .child(top)
                .child(
                    div()
                        .id("meetings-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .child(body),
                ),
        )
    }

    fn meeting_view(&mut self, path: &Path, cx: &mut Context<Self>) -> impl IntoElement {
        let (lines, notes, summary) = match &self.viewing {
            Some(open) => (
                open.meeting.lines.clone(),
                open.meeting.notes.clone(),
                open.meeting.summary.clone(),
            ),
            None => (Vec::new(), Vec::new(), None),
        };
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_string();
        let line_label = match lines.len() {
            0 => "no transcript".to_string(),
            1 => "1 line".to_string(),
            n => format!("{n} lines"),
        };
        let subtitle = format!("{} · {line_label}", when(&name));

        let mut rows = div().v_flex().gap_0();
        match self.tab {
            Tab::Transcript => {
                if lines.is_empty() {
                    rows = rows.child(
                        Label::new("No transcript in this file.")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    );
                }
                for (index, line) in lines.iter().enumerate() {
                    rows = rows.child(line_row(
                        format!("saved-line-{index}"),
                        line.channel,
                        line.at,
                        &line.text,
                        cx,
                    ));
                }
            }
            Tab::Notes => {
                if notes.is_empty() {
                    rows = rows.child(
                        Label::new("No notes yet.")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    );
                }
                for (index, note) in notes.iter().enumerate() {
                    rows = rows.child(note_row(
                        format!("saved-note-{index}"),
                        note.at,
                        &note.text,
                        cx,
                    ));
                }
            }
            Tab::Summary => match &summary {
                Some(summary) if !summary.markdown.is_empty() => {
                    for (index, line) in summary.markdown.lines().enumerate() {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            rows = rows.child(div().h(px(6.)));
                        } else if let Some(heading) = trimmed.strip_prefix('#') {
                            rows = rows.child(
                                Label::new(heading.trim_start_matches('#').trim().to_string())
                                    .id(format!("summary-heading-{index}"))
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .pt(px(8.)),
                            );
                        } else {
                            rows = rows.child(
                                Label::new(trimmed.to_string())
                                    .id(format!("summary-line-{index}"))
                                    .text_base()
                                    .line_height(rems(1.45)),
                            );
                        }
                    }
                }
                _ => {
                    rows = rows.child(
                        Label::new("No summary yet. Summaries arrive in the next step.")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    );
                }
            },
        }

        let notes_label = if notes.is_empty() {
            "Notes".to_string()
        } else {
            format!("Notes ({})", notes.len())
        };
        let tabs = TabBar::new("meeting-tabs")
            .segmented()
            .selected_index(match self.tab {
                Tab::Transcript => 0,
                Tab::Notes => 1,
                Tab::Summary => 2,
            })
            .on_click(cx.listener(|this, index: &usize, _window, cx| {
                this.tab = match *index {
                    0 => Tab::Transcript,
                    1 => Tab::Notes,
                    _ => Tab::Summary,
                };
                cx.notify();
            }))
            .children(vec![
                UiTab::new().label("Transcript"),
                UiTab::new().label(notes_label),
                UiTab::new().label("Summary"),
            ]);

        let for_reveal = path.to_path_buf();
        let for_copy = path.to_path_buf();
        let title_text = self
            .sessions
            .iter()
            .find(|entry| entry.path == path)
            .map(title_of)
            .unwrap_or_else(|| "Meeting".to_string());
        let title_row = if self.renaming {
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .children(self.title_input.as_ref().map(|input| {
                            Input::new(input).aria_label("Meeting title")
                        })),
                )
                .child(
                    Button::new("rename-done")
                        .compact()
                        .label("Done")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.renaming = false;
                            this.sessions = session::list();
                            cx.notify();
                        })),
                )
        } else {
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(title_text)
                            .text_3xl()
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
                )
                .child(
                    Button::new("rename")
                        .ghost()
                        .compact()
                        .label("Rename")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.renaming = true;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("reveal")
                        .ghost()
                        .compact()
                        .icon(IconName::FolderOpen)
                        .label("Reveal")
                        .on_click(move |_, _, _| {
                            let _ = std::process::Command::new("open")
                                .arg("-R")
                                .arg(&for_reveal)
                                .spawn();
                        }),
                )
                .child(
                    Button::new("copy")
                        .ghost()
                        .compact()
                        .icon(IconName::Copy)
                        .label("Copy")
                        .on_click(move |_, _, _| {
                            if let Ok(text) = std::fs::read_to_string(&for_copy) {
                                if let Ok(mut child) = std::process::Command::new("pbcopy")
                                    .stdin(std::process::Stdio::piped())
                                    .spawn()
                                {
                                    use std::io::Write;
                                    if let Some(stdin) = child.stdin.as_mut() {
                                        let _ = stdin.write_all(text.as_bytes());
                                    }
                                }
                            }
                        }),
                )
        };
        let heading = div()
            .v_flex()
            .gap_2()
            .w_full()
            .child(title_row)
            .child(
                Label::new(subtitle)
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(heading)
            .child(divider(cx))
            .child(div().h_flex().w_full().child(tabs));

        centered(
            column()
                .children(self.notice_view(cx))
                .child(top)
                .child(
                    div()
                        .id("meeting-body")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .child(rows),
                ),
        )
    }

    fn settings_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = session::directory();
        let folder_label = folder.display().to_string();

        let transcription = card(cx).p_5().gap_2().child(
            Label::new("Transcription")
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            Label::new("Meetlog sends each recording to this endpoint. Point it at a local STT Bridge or any compatible server.")
                .text_sm()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .w_full()
                .mt(px(8.))
                .child(Input::new(&self.endpoint).aria_label("Transcription endpoint")),
        )
        .child(
            Label::new("Saved as you type.")
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        );

        let storage = card(cx).p_5().gap_2().child(
            Label::new("Recordings")
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            Label::new("One markdown file per meeting, named by start time.")
                .text_sm()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .mt(px(8.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new(folder_label)
                                .text_sm()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    Button::new("reveal-folder")
                        .outline()
                        .compact()
                        .icon(IconName::FolderOpen)
                        .label("Reveal")
                        .on_click(move |_, _, _| {
                            let _ = std::fs::create_dir_all(&folder);
                            let _ = std::process::Command::new("open").arg(&folder).spawn();
                        }),
                ),
        );

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading(
                "Settings",
                "Endpoint and where recordings are kept.",
                div(),
                cx,
            ))
            .child(divider(cx));

        centered(
            column()
                .children(self.notice_view(cx))
                .child(top)
                .child(
                    div()
                        .id("settings-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .v_flex()
                        .gap_4()
                        .child(transcription)
                        .child(storage),
                ),
        )
    }
}

fn card(cx: &mut Context<Meetlog>) -> Div {
    div()
        .v_flex()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
}

fn divider(cx: &mut Context<Meetlog>) -> Div {
    div().w_full().h(px(1.)).bg(cx.theme().border)
}

fn column() -> Div {
    div()
        .v_flex()
        .gap_5()
        .w_full()
        .max_w(px(760.))
        .h_full()
        .min_h_0()
        .px(px(36.))
        .py(px(32.))
}

fn centered(inner: Div) -> Div {
    div()
        .h_flex()
        .justify_center()
        .size_full()
        .min_h_0()
        .min_w_0()
        .child(inner)
}

fn page_heading(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: impl IntoElement,
    cx: &mut Context<Meetlog>,
) -> Div {
    div()
        .h_flex()
        .items_start()
        .justify_between()
        .gap_4()
        .w_full()
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(title)
                        .text_3xl()
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    Label::new(subtitle)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .child(div().flex_shrink_0().child(actions))
}

fn notice_banner(notice: &Notice, cx: &mut Context<Meetlog>) -> Div {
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
                .child(Label::new(notice.message.clone()).text_sm()),
        )
        .children(notice.fix.map(|url| {
            Button::new("notice-fix")
                .compact()
                .label("Open Settings")
                .on_click(move |_, _, _| {
                    let _ = std::process::Command::new("open").arg(url).spawn();
                })
        }))
}

fn line_row(
    id: String,
    channel: usize,
    at: f64,
    text: &str,
    cx: &mut Context<Meetlog>,
) -> impl IntoElement {
    let you = channel == 0;
    div()
        .id(id)
        .h_flex()
        .items_start()
        .gap_3()
        .w_full()
        .py(px(6.))
        .child(
            div().w(px(44.)).flex_shrink_0().child(
                Label::new(clock(at))
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground),
            ),
        )
        .child(
            div().w(px(44.)).flex_shrink_0().child(
                Label::new(if you { "You" } else { "Them" })
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if you {
                        cx.theme().foreground
                    } else {
                        cx.theme().muted_foreground
                    }),
            ),
        )
        .child(
            div().flex_1().min_w_0().child(
                Label::new(text.to_string())
                    .text_base()
                    .line_height(rems(1.5)),
            ),
        )
}

fn note_row(id: String, at: f64, text: &str, cx: &mut Context<Meetlog>) -> impl IntoElement {
    div()
        .id(id)
        .h_flex()
        .items_start()
        .gap_3()
        .w_full()
        .py(px(6.))
        .child(
            div().w(px(44.)).flex_shrink_0().child(
                Label::new(clock(at))
                    .text_xs()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_color(cx.theme().muted_foreground),
            ),
        )
        .child(
            div().flex_1().min_w_0().child(
                Label::new(text.to_string())
                    .text_base()
                    .line_height(rems(1.5)),
            ),
        )
}

fn pump(lines: Receiver<Line>, cx: &mut Context<Meetlog>) {
    cx.spawn(|this: WeakEntity<Meetlog>, cx: &mut AsyncApp| {
        let mut cx = cx.clone();
        async move {
            loop {
                match lines.recv_timeout(Duration::from_millis(150)) {
                    Ok(line) => {
                        let updated = this.update(&mut cx, |this, cx| {
                            if let Some(session) = this.session.as_mut() {
                                if let Err(err) = session.append(line.channel, line.at, &line.text) {
                                    eprintln!("session: {err:#}");
                                }
                            }
                            this.lines.push(line);
                            cx.notify();
                        });
                        if updated.is_err() {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
            }
        }
    })
    .detach();
}

impl Render for Meetlog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.sidebar(window, cx);
        let route = self.route.clone();
        let body = if self.live && self.handle.is_some() {
            self.live_view(cx).into_any_element()
        } else {
            match route {
                Route::Meetings => self.meetings_view(cx).into_any_element(),
                Route::Meeting(path) => self.meeting_view(&path, cx).into_any_element(),
                Route::Settings => self.settings_view(cx).into_any_element(),
            }
        };

        div()
            .v_flex()
            .size_full()
            .child(TitleBar::new())
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(sidebar)
                    .child(body),
            )
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                window_min_size: Some(size(px(820.), px(560.))),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let view = cx.new(|cx| Meetlog::new(window, cx));
                if std::env::var("MEETLOG_AUTOSTART").is_ok() {
                    view.update(cx, |this, cx| this.autostart(cx));
                }
                view
            })
            .detach_and_log_err(cx);
        });
}
