#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

extern crate gpui_kit as gpui;

use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::label::Label;
use gpui_kit::component::menu::{
    ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem,
};
use gpui_kit::component::progress::Progress;
use gpui_kit::base::{transition, ElementExt, Transition};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab as UiTab, TabBar};
use gpui_kit::component::text::TextView;
use gpui_kit::component::TitleBar;
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::*;
use tenca::config::{Config, EngineMode, RemoteProvider, TranscriptionMode, DEFAULT_SUMMARY_PRESET};
use tenca::engine::{DownloadState, Engine, EngineState, EngineStatus, ModelInfo};
use tenca::errors;
use tenca::export::{self, ExportKind};
use tenca::meeting::{self, Meeting, Note};
use tenca::playback::{self, Playback};
use tenca::platform;
use tenca::preflight;
use tenca::session::{self, Session};
use tenca::summarize;
use tenca::stream::{self, Handle, Line};
use tenca::system::{self, Permission};
use tenca::tray;
use tenca::uninstall;
use tenca::updates;
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq)]
enum Route {
    Welcome,
    Meetings,
    Meeting(PathBuf),
    Settings,
}

#[derive(Clone)]
enum UpdateState {
    Idle,
    Checking,
    Latest,
    Available(updates::Release),
    Downloading(updates::Release),
    Ready(PathBuf, String),
    Failed(String),
}

actions!(
    tenca,
    [
        NewMeeting,
        StopRecording,
        ShowMeetings,
        ShowLive,
        ShowSettings,
        ToggleSidebar,
        FocusSearch
    ]
);

const TENCA_ICON_ASSET: &str = "tenca/icon.png";

struct TencaAssets;

impl AssetSource for TencaAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == TENCA_ICON_ASSET {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/tenca-128.png"
            ))));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut assets = gpui_kit::assets::AllAssets.list(path)?;
        if TENCA_ICON_ASSET.starts_with(path) {
            assets.push(SharedString::from(TENCA_ICON_ASSET));
        }
        Ok(assets)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SpeakerFilter {
    All,
    You,
    Them(Option<usize>),
}

fn speaker_matches(filter: SpeakerFilter, channel: usize, speaker: Option<usize>) -> bool {
    match filter {
        SpeakerFilter::All => true,
        SpeakerFilter::You => channel == 0,
        SpeakerFilter::Them(_) if channel == 0 => false,
        SpeakerFilter::Them(label) => speaker == label,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Transcript,
    Notes,
    Summary,
}

#[derive(Clone, Copy, PartialEq)]
enum SettingsSection {
    Transcription,
    Summary,
    Recordings,
    App,
}

impl SettingsSection {
    const ALL: [Self; 4] = [
        Self::Transcription,
        Self::Summary,
        Self::Recordings,
        Self::App,
    ];

    fn slug(self) -> &'static str {
        match self {
            Self::Transcription => "transcription",
            Self::Summary => "summary",
            Self::Recordings => "recordings",
            Self::App => "app",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Transcription => "Transcription",
            Self::Summary => "Summary",
            Self::Recordings => "Recordings",
            Self::App => "App",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Transcription => "Engine, models and timing",
            Self::Summary => "Model, presets and auto summary",
            Self::Recordings => "Meeting folder and files",
            Self::App => "Updates and uninstall",
        }
    }

    fn intro(self) -> &'static str {
        match self {
            Self::Transcription => "Choose where audio is transcribed and when the transcript appears.",
            Self::Summary => "Send finished transcripts and notes to an OpenAI-compatible model.",
            Self::Recordings => "Where Tenca keeps meeting notes and audio files.",
            Self::App => "Version, updates and removing Tenca from this Mac.",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Transcription => IconName::AudioLines,
            Self::Summary => IconName::NotebookPen,
            Self::Recordings => IconName::FolderClosed,
            Self::App => IconName::Package,
        }
    }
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
    progress: Option<f32>,
}

impl Notice {
    fn info(message: impl Into<String>) -> Self {
        Self {
            kind: NoticeKind::Info,
            message: message.into(),
            fix: None,
            progress: None,
        }
    }

    fn error(message: impl Into<String>, fix: Option<&'static str>) -> Self {
        Self {
            kind: NoticeKind::Error,
            message: message.into(),
            fix,
            progress: None,
        }
    }
}

struct Open {
    meeting: Meeting,
}

struct Finishing {
    path: PathBuf,
}

struct UndoNote {
    path: PathBuf,
    index: usize,
    note: Note,
}

struct UndoSummary {
    path: PathBuf,
    markdown: String,
    model: Option<String>,
}

struct PresetDraft {
    index: Option<usize>,
    name: Entity<InputState>,
    instructions: Entity<TextareaState>,
    error: Option<String>,
}

struct RecordingControl {
    main: Entity<Tenca>,
    main_window: AnyWindowHandle,
    _observe: Subscription,
    overlay: bool,
    bar_pos: Point<Pixels>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
}

impl RecordingControl {
    fn new(
        main: Entity<Tenca>,
        main_window: AnyWindowHandle,
        overlay: bool,
        bar_pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&main, |_, _, cx| cx.notify());
        Self {
            main,
            main_window,
            _observe: observe,
            overlay,
            bar_pos,
            drag: None,
        }
    }

    fn clamp_bar_position(pos: Point<Pixels>, area: gpui_kit::Size<Pixels>) -> Point<Pixels> {
        let max_x = (area.width - px(440.)).max(px(0.));
        let max_y = (area.height - px(76.)).max(px(0.));
        point(
            pos.x.max(px(0.)).min(max_x),
            pos.y.max(px(0.)).min(max_y),
        )
    }

    fn start_drag(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.overlay {
            window.start_window_move();
            return;
        }
        self.drag = Some((event.position, self.bar_pos));
        // Accept pointer motion anywhere on the transparent overlay while dragging.
        window.set_input_region(None);
        cx.notify();
    }

    fn drag_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((origin, start_pos)) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_drag(window, cx);
            return;
        }
        let desired = point(
            start_pos.x + (event.position.x - origin.x),
            start_pos.y + (event.position.y - origin.y),
        );
        let pos = Self::clamp_bar_position(desired, window.viewport_size());
        if pos != self.bar_pos {
            self.bar_pos = pos;
            cx.notify();
        }
    }

    fn finish_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_none() {
            return;
        }
        if self.overlay {
            let rect = Bounds::new(self.bar_pos, size(px(440.), px(76.)));
            window.set_input_region(Some(&[rect]));
            let pos = self.bar_pos;
            self.main.update(cx, |tenca, _| tenca.control_pos = Some(pos));
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let main = self.main.clone();
        let _ = self.main_window.update(cx, |_, window, cx| {
            let _ = main.update(cx, |tenca, cx| tenca.stop(window, cx));
        });
    }

    fn open_main(&mut self, cx: &mut Context<Self>) {
        platform::restore_minimized();
        let main = self.main.clone();
        let _ = self.main_window.update(cx, |_, window, cx| {
            let _ = main.update(cx, |tenca, cx| {
                tenca.live = true;
                cx.notify();
            });
            cx.activate(true);
            window.activate_window();
        });
    }
}

#[cfg(target_os = "macos")]
fn control_window_kind(_layer_shell: bool) -> WindowKind {
    WindowKind::PopUp
}

#[cfg(target_os = "linux")]
fn control_window_kind(layer_shell: bool) -> WindowKind {
    if layer_shell {
        WindowKind::LayerShell(gpui_kit::layer_shell::LayerShellOptions {
            namespace: "tenca-control".to_string(),
            layer: gpui_kit::layer_shell::Layer::Overlay,
            anchor: gpui_kit::layer_shell::Anchor::TOP | gpui_kit::layer_shell::Anchor::LEFT,
            exclusive_zone: Some(px(0.)),
            exclusive_edge: None,
            margin: Some((px(0.), px(0.), px(0.), px(0.))),
            keyboard_interactivity: gpui_kit::layer_shell::KeyboardInteractivity::None,
        })
    } else {
        WindowKind::Floating
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn control_window_kind(_layer_shell: bool) -> WindowKind {
    WindowKind::Floating
}

impl Render for RecordingControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (elapsed, level) = {
            let main = self.main.read(cx);
            (
                main.started
                    .map(|started| started.elapsed().as_secs_f64())
                    .unwrap_or(0.0),
                main.level,
            )
        };
        let bar = div()
            .size_full()
            .h_flex()
            .items_center()
            .gap_3()
            .px_4()
            .bg(cx.theme().background)
            .child(
                div()
                    .id("control-drag")
                    .flex_shrink_0()
                    .cursor_move()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.start_drag(event, window, cx)
                        }),
                    )
                    .child(
                        Icon::new(IconName::GripVertical)
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .w(px(8.))
                    .h(px(8.))
                    .rounded_full()
                    .bg(cx.theme().danger),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(1.))
                    .flex_shrink_0()
                    .child(
                        Label::new(clock(elapsed))
                            .text_xl()
                            .line_height(rems(1.75))
                            .font_family(cx.theme().mono_font_family.clone())
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        Label::new("Recording")
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Label::new("Microphone")
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(meter_bar("control-mic-level", level, 96., window, cx)),
            )
            .child(
                Button::new("control-open")
                    .ghost()
                    .compact()
                    .icon(IconName::Maximize2)
                    .label("Open")
                    .tooltip("Open Tenca")
                    .on_click(cx.listener(|this, _, _, cx| this.open_main(cx))),
            )
            .child(
                Button::new("control-stop")
                    .danger()
                    .compact()
                    .icon(IconName::Square)
                    .label("Stop")
                    .tooltip("Stop recording")
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            );

        // Root's window border supplies the rounded frame and shadow on Linux
        // client-decorated windows; the Wayland layer-shell overlay is rootless,
        // so it draws its own movable card instead so it is not clipped or
        // double-framed.
        if self.overlay {
            let pos = Self::clamp_bar_position(self.bar_pos, window.viewport_size());
            div()
                .id("control-overlay")
                .relative()
                .size_full()
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.drag_move(event, window, cx)
                }))
                .capture_any_mouse_up(cx.listener(|this, _: &MouseUpEvent, window, cx| {
                    this.finish_drag(window, cx)
                }))
                .child(
                    div()
                        .absolute()
                        .left(pos.x)
                        .top(pos.y)
                        .w(px(440.))
                        .h(px(76.))
                        .child(
                            bar.rounded(px(14.))
                                .border_1()
                                .border_color(cx.theme().border)
                                .overflow_hidden()
                                .shadow_md(),
                        ),
                )
                .into_any_element()
        } else {
            bar.into_any_element()
        }
    }
}

enum Prep {
    Phase(String),
    Done(Result<preflight::Report, String>),
}

struct Tenca {
    config: Config,
    endpoint: Entity<InputState>,
    engine: Engine,
    engine_model: Entity<InputState>,
    remote_model: Entity<InputState>,
    remote_key: Entity<InputState>,
    remote_language: Entity<InputState>,
    engine_models: Vec<ModelInfo>,
    model_cache: HashMap<String, bool>,
    model_downloads: HashMap<String, DownloadState>,
    engine_status: EngineStatus,
    engine_applying: bool,
    query: Entity<InputState>,
    title_input: Option<Entity<InputState>>,
    subscriptions: Vec<Subscription>,
    notice: Option<Notice>,
    level: f32,
    lines: Vec<Line>,
    handle: Option<Handle>,
    finishing: Option<Finishing>,
    session: Option<Session>,
    sessions: Vec<session::Entry>,
    search_query: String,
    search_results: Vec<session::Entry>,
    viewing: Option<Open>,
    route: Route,
    live: bool,
    started: Option<Instant>,
    tab: Tab,
    settings_section: SettingsSection,
    renaming: bool,
    note_input: Entity<InputState>,
    notes: Vec<Note>,
    transcript_scroll: ScrollHandle,
    editing_note: Option<usize>,
    note_edit: Option<Entity<InputState>>,
    summary_endpoint: Entity<InputState>,
    summary_model: Entity<InputState>,
    summary_key: Entity<InputState>,
    summary_target: Option<PathBuf>,
    summary_error: Option<(PathBuf, String)>,
    summary_preset_draft: Option<PresetDraft>,
    focus_handle: FocusHandle,
    speaker: SpeakerFilter,
    confirm_delete: bool,
    live_scroll: ScrollHandle,
    checking: bool,
    update: UpdateState,
    auto_updates_started: bool,
    update_in_flight: bool,
    confirm_uninstall: bool,
    delete_meetings: bool,
    playback: Option<Playback>,
    confirm_audio_delete: bool,
    undo_note: Option<UndoNote>,
    undo_summary: Option<UndoSummary>,
    follow_playback: bool,
    audio_bar_bounds: Rc<Cell<Bounds<Pixels>>>,
    download_rates: HashMap<String, DownloadRate>,
    main_window: AnyWindowHandle,
    main_visible: bool,
    main_active: bool,
    _visibility: Option<Subscription>,
    _activation: Option<Subscription>,
    control_window: Option<AnyWindowHandle>,
    control_opening: bool,
    control_pos: Option<Point<Pixels>>,
    tray: Option<tray::Tray>,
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

fn progress_bar(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    fraction: f32,
    loading: bool,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    let value = if loading {
        0.0
    } else {
        fraction.clamp(0.0, 1.0) * 100.0
    };
    Progress::new(id)
        .value(value)
        .loading(loading)
        .color(cx.theme().primary)
        .accessibility_label(label)
        .h(px(6.))
}

#[derive(Clone, Debug)]
struct DownloadRate {
    last_bytes: u64,
    last_at: Option<Instant>,
    speed: f64,
}

impl DownloadRate {
    fn starting(now: Instant) -> Self {
        Self {
            last_bytes: 0,
            last_at: Some(now),
            speed: 0.0,
        }
    }

    fn tracking(bytes: u64, now: Instant) -> Self {
        Self {
            last_bytes: bytes,
            last_at: Some(now),
            speed: 0.0,
        }
    }

    fn observe(&mut self, downloaded: u64, now: Instant) -> f64 {
        let Some(last_at) = self.last_at else {
            self.last_at = Some(now);
            self.last_bytes = downloaded;
            return 0.0;
        };
        if downloaded < self.last_bytes {
            self.last_bytes = downloaded;
            self.last_at = Some(now);
            self.speed = 0.0;
        } else if downloaded > self.last_bytes {
            let dt = now.duration_since(last_at).as_secs_f64();
            if dt >= 0.05 {
                let instant = (downloaded - self.last_bytes) as f64 / dt;
                self.speed = if self.speed <= 0.0 {
                    instant
                } else {
                    self.speed * 0.7 + instant * 0.3
                };
                self.last_bytes = downloaded;
                self.last_at = Some(now);
            }
        } else if self.speed <= 0.0 {
            self.last_at = Some(now);
        } else if now.duration_since(last_at).as_secs_f64() > 4.0 {
            self.speed = 0.0;
            self.last_at = Some(now);
        }
        self.speed
    }
}

fn speed_text(bytes_per_second: f64) -> Option<String> {
    if !bytes_per_second.is_finite() || bytes_per_second < 1.0 {
        return None;
    }
    Some(format!(
        "{}/s",
        uninstall::human_size(bytes_per_second.round() as u64)
    ))
}

fn span_text(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds % 3600) / 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// Progress text with speed and ETA; `include_file` adds the current file name.
fn download_status(download: &DownloadState, speed: f64, include_file: bool) -> String {
    if download.total == 0 {
        return "Preparing download…".to_string();
    }
    let mut text = format!(
        "{} ({:.0}%)",
        download.bytes_label(),
        download.fraction() * 100.0
    );
    if let Some(rate) = speed_text(speed) {
        text.push_str(" · ");
        text.push_str(&rate);
        if download.total > download.downloaded {
            let remaining = download.total - download.downloaded;
            let seconds = (remaining as f64 / speed).ceil() as u64;
            text.push_str(" · ");
            text.push_str(&span_text(seconds));
            text.push_str(" left");
        }
    }
    if include_file && !download.file.is_empty() {
        text.push_str(" · ");
        text.push_str(&download.file);
    }
    text
}

fn engine_notice(status: &EngineStatus, speed: f64) -> (String, Option<f32>) {
    if let Some(error) = &status.error {
        let message = if error.starts_with("Local engine")
            || error.starts_with("The local engine")
            || error.starts_with("Couldn't start the local engine")
            || error.starts_with("llama.cpp")
            || error.starts_with("Download ")
            || error.starts_with("Choose a model")
        {
            error.clone()
        } else {
            format!("Local engine: {error}")
        };
        return (message, None);
    }
    if let Some(download) = &status.download {
        return (
            format!(
                "Local engine: downloading model · {}",
                download_status(download, speed, false)
            ),
            Some(download.fraction()),
        );
    }
    if status.phase.is_empty() {
        (
            "Checking the endpoint, permissions and input…".to_string(),
            None,
        )
    } else {
        (format!("Local engine: {}", status.phase), None)
    }
}

fn meter_bar(
    id: &'static str,
    level: f32,
    width: f32,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let easing = cx.theme().motion_tokens().easing_move.clone();
    let animated = transition(
        id,
        level.clamp(0.0, 1.0),
        Transition::new(Duration::from_millis(80)).easing(easing),
        window,
        cx,
    );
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
                .w(px(width * animated)),
        )
}

fn level_bar(level: f32, window: &mut Window, cx: &mut Context<Tenca>) -> impl IntoElement {
    meter_bar("mic-level", level, 140., window, cx)
}

impl Tenca {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut config = Config::load();
        let engine = Engine::new();
        let engine_models = Engine::registry();
        let model_ids: Vec<String> = engine_models
            .iter()
            .map(|model| model.id.clone())
            .collect();
        let model_cache = tenca::engine::cached_model_ids(&model_ids);
        let model_downloads = engine.downloads();
        let local = match config.engine_mode {
            Some(EngineMode::Local) => true,
            Some(EngineMode::External) => false,
            None => {
                tenca::engine::local_endpoint_port(&config.base_url)
                    == Some(engine.shared_config().port)
            }
        };
        if config.engine_mode.is_none() {
            config.engine_mode = Some(if local {
                EngineMode::Local
            } else {
                EngineMode::External
            });
        }
        engine.set_local_managed(local);
        let initial_base = if local {
            engine.local_endpoint()
        } else {
            config.base_url.clone()
        };
        let engine_status = engine.status(&initial_base);
        let endpoint = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.base_url.clone())
                .placeholder("https://api.example.com/v1")
        });
        let engine_model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(engine.configured_model())
                .placeholder("CohereLabs/cohere-transcribe-2.0")
        });
        let remote_model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.remote.model.clone())
                .placeholder(config.remote.provider.default_model())
        });
        let remote_key = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.remote.api_key.clone())
                .placeholder("API key")
                .masked(true)
        });
        let remote_language = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.remote.language.clone())
                .placeholder("Auto or e.g. es")
        });
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search meetings"));
        let note_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Add a note and press Enter")
        });
        let summary_endpoint = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.summary.base_url.clone())
                .placeholder("https://openrouter.ai/api/v1")
        });
        let summary_model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.summary.model.clone())
                .placeholder("openai/gpt-4o-mini")
        });
        let summary_key = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.summary.api_key.clone())
                .placeholder("sk-...")
                .masked(true)
        });
        let subscriptions = vec![
            cx.subscribe_in(&summary_endpoint, window, {
                let summary_endpoint = summary_endpoint.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.summary.base_url =
                            summary_endpoint.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&summary_model, window, {
                let summary_model = summary_model.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.summary.model =
                            summary_model.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&summary_key, window, {
                let summary_key = summary_key.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.summary.api_key =
                            summary_key.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&note_input, window, {
                move |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.add_note(window, cx);
                    }
                }
            }),
            cx.subscribe_in(&engine_model, window, {
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.apply_engine_model(cx);
                    }
                }
            }),
            cx.subscribe_in(&query, window, {
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.apply_search(cx);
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
            cx.subscribe_in(&remote_model, window, {
                let remote_model = remote_model.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.remote.model =
                            remote_model.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&remote_key, window, {
                let remote_key = remote_key.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.remote.api_key =
                            remote_key.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&remote_language, window, {
                let remote_language = remote_language.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.remote.language =
                            remote_language.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
        ];
        let initial_sessions = session::list();
        let mut this = Self {
            config,
            endpoint,
            engine,
            engine_model,
            remote_model,
            remote_key,
            remote_language,
            engine_models,
            model_cache,
            model_downloads,
            engine_status,
            engine_applying: false,
            query,
            title_input: None,
            subscriptions,
            notice: None,
            level: 0.0,
            lines: Vec::new(),
            handle: None,
            finishing: None,
            session: None,
            sessions: initial_sessions.clone(),
            search_query: String::new(),
            search_results: initial_sessions,
            viewing: None,
            route: Route::Meetings,
            live: false,
            started: None,
            tab: Tab::Transcript,
            settings_section: SettingsSection::Transcription,
            renaming: false,
            note_input,
            notes: Vec::new(),
            transcript_scroll: ScrollHandle::new(),
            editing_note: None,
            note_edit: None,
            summary_endpoint,
            summary_model,
            summary_key,
            summary_target: None,
            summary_error: None,
            summary_preset_draft: None,
            focus_handle: cx.focus_handle(),
            speaker: SpeakerFilter::All,
            confirm_delete: false,
            live_scroll: ScrollHandle::new(),
            checking: false,
            update: UpdateState::Idle,
            auto_updates_started: false,
            update_in_flight: false,
            confirm_uninstall: false,
            delete_meetings: false,
            playback: None,
            confirm_audio_delete: false,
            undo_note: None,
            undo_summary: None,
            follow_playback: true,
            audio_bar_bounds: Rc::new(Cell::new(Bounds::default())),
            download_rates: HashMap::new(),
            main_window: window.window_handle(),
            main_visible: window.visibility().is_visible(),
            main_active: window.is_window_active(),
            _visibility: None,
            _activation: None,
            control_window: None,
            control_opening: false,
            control_pos: None,
            tray: None,
        };
        if !this.config.onboarded {
            this.route = Route::Welcome;
        }
        let engine = this.engine.clone();
        let quit = cx.on_app_quit(move |this, _cx| {
            this.stop_playback();
            this.tray.take();
            if let Some(handle) = this.handle.take() {
                handle.cancel();
                handle.stop();
            }
            engine.shutdown();
            async {}
        });
        this.subscriptions.push(quit);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |tenca, cx| {
                if tenca.handle.is_some() || tenca.finishing.is_some() {
                    if tenca.handle.is_some() && tenca.finishing.is_none() {
                        tenca.notice = Some(Notice::info(
                            "Stop the recording before closing this window.",
                        ));
                        cx.notify();
                    }
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        this.watch_engine(cx);
        this.start_auto_updates(cx);
        match tray::Tray::new() {
            Ok((tray, actions)) => {
                this.tray = Some(tray);
                this.watch_tray(actions, cx);
            }
            Err(err) => eprintln!("tray: {err:#}"),
        }
        this.sync_tray();
        window.focus(&this.focus_handle, cx);
        match std::env::var("TENCA_VIEW").as_deref() {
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

    fn apply_search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().trim().to_string();
        self.search_query = text.clone();
        self.search_results = if text.is_empty() {
            self.sessions.clone()
        } else {
            session::search(&text)
        };
    }

    fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        self.sessions = session::list();
        self.apply_search(cx);
    }

    fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.apply_search(cx);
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
                        this.notice = Some(Notice::error(err.to_string(), None));
                    }
                    this.refresh_sessions(cx);
                    cx.notify();
                }
            });
        self.subscriptions.push(subscription);
        self.title_input = Some(input);
    }

    fn rename_entry(
        &mut self,
        entry: session::Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(entry, window, cx);
        self.renaming = true;
        if let Some(input) = self.title_input.clone() {
            let handle = input.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
            input.update(cx, |input, cx| input.select_all(window, cx));
        }
        cx.notify();
    }

    fn request_delete_entry(
        &mut self,
        entry: session::Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(entry, window, cx);
        self.confirm_delete = true;
        self.confirm_audio_delete = false;
        cx.notify();
    }

    fn open(&mut self, entry: session::Entry, window: &mut Window, cx: &mut Context<Self>) {
        if self.finishing.is_some() {
            self.live = true;
            cx.notify();
            return;
        }
        self.stop_playback();
        let title = title_of(&entry);
        self.attach_title(&entry.path, title, window, cx);
        self.viewing = Some(Open {
            meeting: meeting::read(&entry.path).unwrap_or_default(),
        });
        self.tab = Tab::Transcript;
        self.renaming = false;
        self.editing_note = None;
        self.note_edit = None;
        self.transcript_scroll = ScrollHandle::new();
        self.summary_error = None;
        self.speaker = SpeakerFilter::All;
        self.confirm_delete = false;
        self.confirm_audio_delete = false;
        self.undo_note = None;
        self.undo_summary = None;
        self.follow_playback = true;
        self.route = Route::Meeting(entry.path);
        self.live = false;
        cx.notify();
    }

    fn stop_playback(&mut self) {
        self.playback = None;
        self.confirm_audio_delete = false;
    }

    fn toggle_audio(&mut self, meeting: &Path, cx: &mut Context<Self>) {
        let audio_path = session::audio_path(meeting);
        if let Some(player) = self.playback.as_mut() {
            if player.path() == audio_path && !player.finished() {
                let paused = player.toggle_pause();
                if !paused {
                    self.follow_playback = true;
                }
                cx.notify();
                return;
            }
        }
        self.start_playback(meeting, 0.0, cx);
    }

    fn seek_audio(&mut self, meeting: &Path, fraction: f32, cx: &mut Context<Self>) {
        let audio_path = session::audio_path(meeting);
        if let Some(player) = self.playback.as_ref() {
            if player.path() == &audio_path && !player.finished() {
                player.seek(fraction);
                self.confirm_audio_delete = false;
                self.follow_playback = true;
                cx.notify();
                return;
            }
        }
        self.start_playback(meeting, fraction, cx);
    }

    /// Start or move playback to `at` seconds of the meeting's audio.
    fn seek_to_time(&mut self, meeting: &Path, at: f64, cx: &mut Context<Self>) {
        let audio_path = session::audio_path(meeting);
        if !audio_path.is_file() {
            return;
        }
        let duration = self
            .playback
            .as_ref()
            .filter(|player| player.path() == audio_path && !player.finished())
            .map(|player| player.duration())
            .unwrap_or_else(|| playback::duration(&audio_path));
        if duration <= 0.0 {
            return;
        }
        let fraction = (at.max(0.0) / duration).clamp(0.0, 1.0) as f32;
        self.seek_audio(meeting, fraction, cx);
    }

    /// Scroll the transcript to the line that is playing now.
    fn follow_current_line(&mut self, cx: &mut Context<Self>) {
        self.follow_playback = true;
        let index = match (self.viewing.as_ref(), self.playback.as_ref()) {
            (Some(open), Some(player)) if !player.finished() => meeting::active_line(
                &open.meeting.lines,
                player.progress() as f64 * player.duration(),
            ),
            _ => None,
        };
        if let Some(index) = index {
            self.tab = Tab::Transcript;
            self.speaker = SpeakerFilter::All;
            self.transcript_scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    fn start_playback(&mut self, meeting: &Path, fraction: f32, cx: &mut Context<Self>) {
        let audio_path = session::audio_path(meeting);
        self.playback = None;
        match Playback::start_at(&audio_path, fraction) {
            Ok(player) => {
                self.playback = Some(player);
                self.confirm_audio_delete = false;
                self.follow_playback = true;
                cx.notify();
                cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
                    let mut cx = cx.clone();
                    async move {
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(120))
                                .await;
                            let keep = this
                                .update(&mut cx, |this, cx| {
                                    if let Some(player) = &this.playback {
                                        if player.finished() {
                                            cx.notify();
                                            false
                                        } else {
                                            cx.notify();
                                            true
                                        }
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false);
                            if !keep {
                                break;
                            }
                        }
                    }
                })
                .detach();
            }
            Err(err) => {
                self.notice = Some(Notice::error(err.to_string(), None));
                cx.notify();
            }
        }
    }

    fn delete_audio(&mut self, meeting: &Path, cx: &mut Context<Self>) {
        let audio_path = session::audio_path(meeting);
        if self
            .playback
            .as_ref()
            .is_some_and(|player| player.path() == audio_path)
        {
            self.stop_playback();
        }
        match std::fs::remove_file(&audio_path) {
            Ok(()) => {
                self.confirm_audio_delete = false;
                self.notice = Some(Notice::info("Deleted meeting audio."));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                self.confirm_audio_delete = false;
            }
            Err(err) => {
                self.confirm_audio_delete = false;
                self.notice = Some(Notice::error(
                    format!(
                        "Couldn't delete the recording: {}.",
                        errors::io_problem(&err)
                    ),
                    None,
                ));
            }
        }
        cx.notify();
    }

    fn copy_export(&mut self, kind: ExportKind, cx: &mut Context<Self>) {
        let Some(meeting) = self.viewing.as_ref().map(|open| &open.meeting) else {
            return;
        };
        platform::copy(&kind.text(meeting));
        self.notice = Some(Notice::info(format!("Copied {}.", kind.label())));
        cx.notify();
    }

    fn save_export(
        &mut self,
        meeting_path: &Path,
        kind: ExportKind,
        cx: &mut Context<Self>,
    ) {
        let Some(meeting) = self.viewing.as_ref().map(|open| &open.meeting) else {
            return;
        };
        let text = kind.text(meeting);
        let label = kind.label();
        let directory = match meeting_path.parent() {
            Some(parent) if parent.is_dir() => parent.to_path_buf(),
            _ => platform::documents_dir(),
        };
        let suggested = export::path(meeting_path, kind)
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| format!("meeting.{}.{}", kind.suffix(), kind.extension()));
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let result = receiver.await;
                let _ = this.update(&mut cx, |this, cx| {
                    match result {
                        Ok(Ok(Some(target))) => match std::fs::write(&target, text) {
                            Ok(()) => {
                                let name = target
                                    .file_name()
                                    .map(|name| name.to_string_lossy().to_string())
                                    .unwrap_or_else(|| target.display().to_string());
                                this.notice = Some(Notice::info(format!("Saved {name}.")));
                            }
                            Err(err) => {
                                this.notice = Some(Notice::error(
                                    format!(
                                        "Couldn't save the {label} to {}: {}.",
                                        target.display(),
                                        errors::io_problem(&err)
                                    ),
                                    None,
                                ));
                            }
                        },
                        Ok(Ok(None)) => {}
                        Ok(Err(err)) => {
                            eprintln!("save dialog: {err:#}");
                            this.notice = Some(Notice::error(
                                "Couldn't open the save dialog. Check that a system file picker is available, then try again.",
                                None,
                            ));
                        }
                        Err(_) => {
                            this.notice = Some(Notice::error(
                                "The save dialog closed before a file was chosen.",
                                None,
                            ));
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn finish_onboarding(&mut self, cx: &mut Context<Self>) {
        self.config.onboarded = true;
        self.config.save();
        self.route = Route::Meetings;
        self.live = false;
        self.notice = None;
        self.checking = false;
        cx.notify();
    }

    fn check_permissions(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.notice = Some(Notice::info(if platform::MACOS {
            "Checking permissions. macOS may ask for your microphone and system audio."
        } else {
            "Checking the microphone and the audio monitor…"
        }));
        cx.notify();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let report = cx
                    .background_executor()
                    .spawn(async move { preflight::permissions() })
                    .await;
                this.update(&mut cx, |this, cx| {
                    this.checking = false;
                    if report.ok() {
                        this.finish_onboarding(cx);
                    } else {
                        this.notice = Some(Notice::error(report.summary(), report.fix()));
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn check_for_updates(&mut self, cx: &mut Context<Self>) {
        if self.update_in_flight || matches!(self.update, UpdateState::Downloading(_)) {
            return;
        }
        self.update_in_flight = true;
        self.update = UpdateState::Checking;
        cx.notify();
        self.spawn_update_check(true, cx);
    }

    fn start_auto_updates(&mut self, cx: &mut Context<Self>) {
        if self.auto_updates_started || !updates::supported() {
            return;
        }
        self.auto_updates_started = true;
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                cx.background_executor()
                    .timer(Duration::from_secs(3))
                    .await;
                // Check on every launch so a release published since the last
                // run is found even when it is within the daily interval.
                let alive = this
                    .update(&mut cx, |this, cx| this.auto_check_updates(true, cx))
                    .is_ok();
                if !alive {
                    return;
                }
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(1800))
                        .await;
                    let alive = this
                        .update(&mut cx, |this, cx| this.auto_check_updates(false, cx))
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn auto_check_updates(&mut self, force: bool, cx: &mut Context<Self>) {
        if !updates::supported()
            || self.config.updates.auto_check != Some(true)
            || self.update_in_flight
            || self.handle.is_some()
            || self.finishing.is_some()
            || self.checking
            || self.live
        {
            return;
        }
        if matches!(
            self.update,
            UpdateState::Downloading(_) | UpdateState::Ready(_, _) | UpdateState::Available(_)
        ) {
            return;
        }
        if !force && !updates::auto_check_due(self.config.updates.last_checked, updates::now_unix()) {
            return;
        }
        self.update_in_flight = true;
        self.spawn_update_check(false, cx);
    }

    fn spawn_update_check(&mut self, manual: bool, cx: &mut Context<Self>) {
        let (tx, rx) = std::sync::mpsc::channel::<Result<Option<updates::Release>, String>>();
        std::thread::spawn(move || {
            let _ = tx.send(updates::check().map_err(|err| err.to_string()));
        });
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    match rx.try_recv() {
                        Ok(result) => {
                            this.update(&mut cx, |this, cx| {
                                this.finish_update_check(result, manual);
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(80))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            if manual {
                                this.update(&mut cx, |this, cx| {
                                    this.update_in_flight = false;
                                    this.update = UpdateState::Failed(
                                        "Couldn't check for updates. Try again.".to_string(),
                                    );
                                    cx.notify();
                                })
                                .ok();
                            } else {
                                this.update(&mut cx, |this, _| {
                                    this.update_in_flight = false;
                                })
                                .ok();
                            }
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn finish_update_check(
        &mut self,
        result: Result<Option<updates::Release>, String>,
        manual: bool,
    ) {
        self.update_in_flight = false;
        let now = updates::now_unix();
        match result {
            Ok(Some(release)) => {
                if !matches!(
                    self.update,
                    UpdateState::Downloading(_) | UpdateState::Ready(_, _)
                ) {
                    self.update = UpdateState::Available(release.clone());
                }
                self.config.updates.last_checked = Some(now);
                self.config.save();
                if !manual {
                    self.announce_update(&release);
                }
            }
            Ok(None) => {
                if !matches!(
                    self.update,
                    UpdateState::Downloading(_) | UpdateState::Ready(_, _)
                ) {
                    self.update = UpdateState::Latest;
                }
                self.config.updates.last_checked = Some(now);
                self.config.save();
            }
            Err(err) => {
                if manual {
                    self.update = UpdateState::Failed(err);
                }
                // Leave `last_checked` alone for automatic checks so the
                // periodic loop retries after a transient network failure.
            }
        }
    }

    fn announce_update(&mut self, release: &updates::Release) {
        if self.config.updates.auto_check != Some(true) {
            return;
        }
        if self.config.updates.notified_version.as_deref() == Some(release.version.as_str()) {
            return;
        }
        self.config.updates.notified_version = Some(release.version.clone());
        self.config.save();
        platform::notify(
            "Tenca update available",
            &format!("Tenca {} is available to download.", release.version),
        );
    }

    fn set_auto_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.config.updates.auto_check = Some(enabled);
        self.config.save();
        if enabled {
            if let UpdateState::Available(release) = self.update.clone() {
                self.announce_update(&release);
            } else {
                self.auto_check_updates(true, cx);
            }
        }
        cx.notify();
    }

    fn download_update(&mut self, release: updates::Release, cx: &mut Context<Self>) {
        if matches!(self.update, UpdateState::Downloading(_)) {
            return;
        }
        self.update = UpdateState::Downloading(release.clone());
        cx.notify();
        let (tx, rx) = std::sync::mpsc::channel::<Result<(PathBuf, String), String>>();
        std::thread::spawn(move || {
            let version = release.version.clone();
            let _ = tx.send(
                updates::download(&release)
                    .map(|path| (path, version))
                    .map_err(|err| err.to_string()),
            );
        });
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    match rx.try_recv() {
                        Ok(result) => {
                            this.update(&mut cx, |this, cx| {
                                this.update = match result {
                                    Ok((path, version)) => UpdateState::Ready(path, version),
                                    Err(err) => UpdateState::Failed(err),
                                };
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            cx.background_executor()
                                .timer(Duration::from_millis(80))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            this.update(&mut cx, |this, cx| {
                                this.update = UpdateState::Failed(
                                    "The update download stopped unexpectedly. Try again.".to_string(),
                                );
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn apply_update(&mut self, archive: PathBuf, version: String, cx: &mut Context<Self>) {
        match updates::apply(&archive) {
            Ok(()) => cx.quit(),
            Err(err) => {
                self.update =
                    UpdateState::Failed(format!("Couldn't install version {version}. {err}"));
                cx.notify();
            }
        }
    }

    fn uninstall_now(&mut self, cx: &mut Context<Self>) {
        let mut paths = vec![uninstall::support_dir()];
        paths.extend(uninstall::app_files());
        if let Some(bundle) = uninstall::bundle_path() {
            paths.push(bundle);
        }
        if self.delete_meetings {
            paths.push(uninstall::documents_dir());
        }
        match uninstall::spawn_removal(&paths) {
            Ok(()) => cx.quit(),
            Err(err) => {
                self.confirm_uninstall = false;
                self.notice = Some(Notice::error(
                    format!(
                        "Couldn't start the uninstall: {}.",
                        errors::io_problem(&err)
                    ),
                    None,
                ));
                cx.notify();
            }
        }
    }

    fn local_mode(&self) -> bool {
        match self.config.engine_mode {
            Some(EngineMode::Local) => true,
            Some(EngineMode::External) => false,
            None => {
                tenca::engine::local_endpoint_port(&self.config.base_url)
                    == Some(self.engine.shared_config().port)
            }
        }
    }

    fn effective_base(&self) -> String {
        if self.local_mode() {
            self.engine.local_endpoint()
        } else {
            self.config.base_url.clone()
        }
    }

    fn set_transcription_mode(&mut self, mode: TranscriptionMode, cx: &mut Context<Self>) {
        if self.handle.is_some() || self.checking || self.engine_applying || self.finishing.is_some() {
            return;
        }
        if self.config.transcription_mode != mode {
            self.config.transcription_mode = mode;
            self.config.save();
            cx.notify();
        }
    }

    fn set_engine_mode(&mut self, mode: EngineMode, cx: &mut Context<Self>) {
        if self.checking || self.engine_applying || self.handle.is_some() {
            return;
        }
        self.config.engine_mode = Some(mode);
        self.config.save();
        let local = mode == EngineMode::Local;
        self.engine.set_local_managed(local);
        if !local {
            self.engine.shutdown();
        }
        self.engine_status = self.engine.status(&self.effective_base());
        self.notice = None;
        cx.notify();
    }

    fn set_remote_provider(
        &mut self,
        provider: RemoteProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.checking || self.engine_applying || self.handle.is_some() {
            return;
        }
        let previous = self.config.remote.provider;
        if previous == provider {
            return;
        }
        let old_base = self.config.base_url.trim().to_string();
        let new_base = provider.default_base();
        if !new_base.is_empty()
            && (old_base.is_empty()
                || old_base == previous.default_base()
                || old_base == tenca::bridge::DEFAULT_BASE)
        {
            self.config.base_url = new_base.to_string();
            self.endpoint.update(cx, |state, cx| {
                state.set_value(new_base, window, cx);
            });
        }
        let old_model = self.config.remote.model.trim().to_string();
        if old_model.is_empty()
            || old_model == previous.default_model()
            || (previous == RemoteProvider::OpenAiCompatible && old_model == "tenca")
        {
            let model = provider.default_model().to_string();
            self.config.remote.model = model.clone();
            self.remote_model
                .update(cx, |state, cx| state.set_value(model, window, cx));
        }
        self.config.remote.provider = provider;
        self.config.save();
        self.notice = None;
        cx.notify();
    }

    fn watch_engine(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let model_ids: Vec<String> = self
            .engine_models
            .iter()
            .map(|model| model.id.clone())
            .collect();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(1500))
                        .await;
                    let base = match this.update(&mut cx, |this, _| this.effective_base()) {
                        Ok(base) => base,
                        Err(_) => break,
                    };
                    let engine = engine.clone();
                    let ids = model_ids.clone();
                    let (status, cache, downloads) = cx
                        .background_executor()
                        .spawn(async move {
                            let status = engine.refresh(&base);
                            let cache = tenca::engine::cached_model_ids(&ids);
                            let downloads = engine.downloads();
                            (status, cache, downloads)
                        })
                        .await;
                    let alive = this
                        .update(&mut cx, |this, cx| {
                            let now = Instant::now();
                            if let Some(download) = &status.download {
                                this.observe_download(&status.configured_model, download, now);
                            }
                            let observed = downloads.clone();
                            for (model, state) in &observed {
                                this.observe_download(model, state, now);
                            }
                            let mut changed = false;
                            if this.engine_status != status {
                                this.engine_status = status;
                                changed = true;
                            }
                            if this.model_cache != cache {
                                this.model_cache = cache;
                                changed = true;
                            }
                            if this.model_downloads != downloads {
                                this.model_downloads = downloads;
                                changed = true;
                            }
                            if changed {
                                cx.notify();
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn observe_download(&mut self, model: &str, state: &DownloadState, now: Instant) {
        if state.total == 0 && state.downloaded == 0 {
            return;
        }
        let rate = self
            .download_rates
            .entry(model.to_string())
            .or_insert_with(|| DownloadRate::tracking(state.downloaded, now));
        rate.observe(state.downloaded, now);
    }

    fn download_rate(&self, model: &str) -> f64 {
        self.download_rates
            .get(model)
            .map(|rate| rate.speed)
            .unwrap_or(0.0)
    }

    fn download_model(&mut self, model: String, label: String, cx: &mut Context<Self>) {
        if self.engine_applying || self.checking {
            return;
        }
        if let Err(err) = self.engine.start_model_download(&model) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.model_downloads
            .insert(model.clone(), DownloadState::default());
        self.download_rates
            .insert(model.clone(), DownloadRate::starting(Instant::now()));
        self.notice = Some(Notice::info(format!("Downloading {label}…")));
        cx.notify();

        let engine = self.engine.clone();
        let worker_model = model.clone();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(150))
                        .await;
                    let progress = engine.model_download(&worker_model);
                    let result = engine.take_model_download_result(&worker_model);
                    let done = this.update(&mut cx, |this, cx| {
                        let model = worker_model.clone();
                        let label = label.clone();
                        if let Some(progress) = progress.clone() {
                            this.observe_download(&model, &progress, Instant::now());
                            let speed = this.download_rate(&model);
                            this.model_downloads.insert(model.clone(), progress.clone());
                            let message = format!(
                                "Downloading {label} · {}",
                                download_status(&progress, speed, false)
                            );
                            let fraction = Some(progress.fraction());
                            if let Some(notice) = &mut this.notice {
                                if notice.message != message || notice.progress != fraction {
                                    notice.message = message;
                                    notice.progress = fraction;
                                    cx.notify();
                                }
                            }
                            false
                        } else if let Some(result) = result {
                            this.model_downloads.remove(&model);
                            this.download_rates.remove(&model);
                            match result {
                                Ok(()) => {
                                    this.model_cache.insert(model, true);
                                    this.notice =
                                        Some(Notice::info(format!("Downloaded {label}.")));
                                }
                                Err(err) => {
                                    this.notice = Some(Notice::error(
                                        format!("Couldn't download {label}. {err}"),
                                        None,
                                    ));
                                }
                            }
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    });
                    match done {
                        Ok(true) | Err(_) => break,
                        Ok(false) => {}
                    }
                }
            }
        })
        .detach();
    }

    fn delete_model_cache(&mut self, model: String, label: String, cx: &mut Context<Self>) {
        if self.engine_applying || self.checking {
            return;
        }
        match self.engine.delete_model(&model) {
            Ok(freed) => {
                self.model_cache.insert(model.clone(), false);
                self.model_downloads.remove(&model);
                self.download_rates.remove(&model);
                if freed > 0 {
                    self.notice = Some(Notice::info(format!(
                        "Deleted {label} (freed {}).",
                        uninstall::human_size(freed)
                    )));
                } else {
                    self.notice = Some(Notice::info(format!("Deleted {label}.")));
                }
                cx.notify();
            }
            Err(err) => {
                self.notice = Some(Notice::error(err.to_string(), None));
                cx.notify();
            }
        }
    }


    fn apply_engine_model(&mut self, cx: &mut Context<Self>) {
        if self.engine_applying || self.checking || self.handle.is_some() || !self.local_mode() {
            return;
        }
        let base = self.effective_base();
        let model = self
            .engine_model
            .read(cx)
            .value()
            .trim()
            .to_string();
        if model.is_empty() {
            self.notice = Some(Notice::error(
                "Choose a model or type a model ID first.",
                None,
            ));
            cx.notify();
            return;
        }
        let normalized = tenca::engine::normalize_model(&model);
        if let Some(entry) = self.engine_models.iter().find(|entry| entry.id == normalized) {
            if !tenca::engine::model_is_cached(&entry.id) {
                let label = if entry.label.is_empty() {
                    entry.id.clone()
                } else {
                    entry.label.clone()
                };
                self.notice = Some(Notice::error(
                    format!(
                        "Download {label} before selecting it, or type a custom model id or path."
                    ),
                    None,
                ));
                cx.notify();
                return;
            }
        }
        self.engine_applying = true;
        self.notice = Some(Notice::info("Applying engine settings…"));
        cx.notify();

        let engine = self.engine.clone();
        let work_base = base.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        std::thread::spawn(move || {
            let _ = tx.send(
                engine
                    .apply_model(&work_base, &model)
                    .map_err(|err| format!("{err}")),
            );
        });

        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    match rx.try_recv() {
                        Ok(result) => {
                            this.update(&mut cx, |this, cx| {
                                this.engine_applying = false;
                                this.engine_status = this.engine.status(&base);
                                match result {
                                    Ok(()) => {
                                        this.notice = Some(Notice::info(format!(
                                            "Local engine ready with {}.",
                                            this.engine_status.model
                                        )));
                                    }
                                    Err(err) => {
                                        this.notice = Some(Notice::error(err, None));
                                    }
                                }
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            this.update(&mut cx, |this, cx| {
                                if !this.engine_applying {
                                    return;
                                }
                                let status = this.engine.status(&base);
                                if let Some(download) = &status.download {
                                    this.observe_download(
                                        &status.configured_model,
                                        download,
                                        Instant::now(),
                                    );
                                }
                                let speed = this.download_rate(&status.configured_model);
                                let (message, progress) = engine_notice(&status, speed);
                                if let Some(notice) = &mut this.notice {
                                    if notice.message != message || notice.progress != progress {
                                        notice.message = message;
                                        notice.progress = progress;
                                        cx.notify();
                                    }
                                }
                            })
                            .ok();
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            this.update(&mut cx, |this, cx| {
                                this.engine_applying = false;
                                this.engine_status = this.engine.status(&base);
                                this.notice = Some(Notice::error(
                                    "Local engine setup stopped unexpectedly. Try again.",
                                    None,
                                ));
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.handle.is_some() {
            self.live = true;
            cx.notify();
            return;
        }
        if self.checking {
            self.live = true;
            cx.notify();
            return;
        }
        if self.engine_applying {
            self.notice = Some(Notice::info(
                "Finish applying the engine settings before starting a meeting.",
            ));
            cx.notify();
            return;
        }
        self.stop_playback();
        if self.local_mode() {
            let model = self.engine.reload_config().model;
            let normalized = tenca::engine::normalize_model(&model);
            if let Some(entry) = self.engine_models.iter().find(|entry| entry.id == normalized) {
                let cached = tenca::engine::model_is_cached(&entry.id)
                    || (self.engine_status.running && self.engine_status.model == entry.id);
                if !cached {
                    let label = if entry.label.is_empty() {
                        entry.id.clone()
                    } else {
                        entry.label.clone()
                    };
                    self.notice = Some(Notice::error(
                        format!(
                            "Download {label} before starting a meeting, or choose a downloaded model in Settings."
                        ),
                        None,
                    ));
                    cx.notify();
                    return;
                }
            }
        } else {
            let base = self.effective_base();
            if let Err(err) = tenca::remote::validate(&base, &self.config.remote) {
                self.notice = Some(Notice::error(err.to_string(), None));
                cx.notify();
                return;
            }
        }
        self.checking = true;
        self.live = true;
        let base = self.effective_base();
        let remote_config = if self.local_mode() {
            None
        } else {
            Some(self.config.remote.clone())
        };
        self.notice = Some(Notice::info(
            "Checking the endpoint, permissions and input…",
        ));
        self.sync_tray();
        cx.notify();

        let engine = self.engine.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Prep>();
        let work_base = base.clone();
        std::thread::spawn(move || {
            let result = match engine.ensure(&work_base) {
                Ok(()) => {
                    let _ = tx.send(Prep::Phase("Checking permissions and input…".to_string()));
                    Ok(match &remote_config {
                        Some(remote) => preflight::run_remote(&work_base, remote),
                        None => preflight::run(&work_base),
                    })
                }
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send(Prep::Done(result));
        });

        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let mut phase: Option<String> = None;
                loop {
                    match rx.try_recv() {
                        Ok(Prep::Phase(line)) => {
                            phase = Some(line.clone());
                            this.update(&mut cx, |this, cx| {
                                if let Some(notice) = &mut this.notice {
                                    if notice.message != line || notice.progress.is_some() {
                                        notice.message = line;
                                        notice.progress = None;
                                        cx.notify();
                                    }
                                }
                            })
                            .ok();
                        }
                        Ok(Prep::Done(result)) => {
                            this.update(&mut cx, |this, cx| {
                                this.checking = false;
                                this.engine_status = this.engine.status(&base);
                                match result {
                                    Ok(report) if report.ok() => this.begin(cx),
                                    Ok(report) => {
                                        eprintln!("preflight: {}", report.summary());
                                        this.notice =
                                            Some(Notice::error(report.summary(), report.fix()));
                                        cx.notify();
                                    }
                                    Err(err) => {
                                        eprintln!("engine: {err}");
                                        this.notice = Some(Notice::error(err, None));
                                        cx.notify();
                                    }
                                }
                                this.sync_tray();
                            })
                            .ok();
                            break;
                        }
                        Err(TryRecvError::Empty) => {
                            if phase.is_none() {
                                this.update(&mut cx, |this, cx| {
                                    let status = this.engine.status(&base);
                                    if let Some(download) = &status.download {
                                        this.observe_download(
                                            &status.configured_model,
                                            download,
                                            Instant::now(),
                                        );
                                    }
                                    let speed = this.download_rate(&status.configured_model);
                                    let (message, progress) = if status.managed {
                                        engine_notice(&status, speed)
                                    } else {
                                        (
                                            "Checking the endpoint, permissions and input…"
                                                .to_string(),
                                            None,
                                        )
                                    };
                                    if let Some(notice) = &mut this.notice {
                                        if notice.message != message || notice.progress != progress {
                                            notice.message = message;
                                            notice.progress = progress;
                                            cx.notify();
                                        }
                                    }
                                })
                                .ok();
                            }
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                        }
                        Err(TryRecvError::Disconnected) => {
                            this.update(&mut cx, |this, cx| {
                                this.checking = false;
                                this.engine_status = this.engine.status(&base);
                                this.notice = Some(Notice::error(
                                    "The local engine stopped unexpectedly. Try again.",
                                    None,
                                ));
                                this.sync_tray();
                                cx.notify();
                            })
                            .ok();
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        self.stop_playback();
        let session = match Session::create() {
            Ok(session) => session,
            Err(err) => {
                self.notice = Some(Notice::error(err.to_string(), None));
                cx.notify();
                return;
            }
        };
        let audio_path = session::audio_path(session.path());
        let remote_config = if self.local_mode() {
            None
        } else {
            Some(self.config.remote.clone())
        };
        let streaming = self.config.transcription_mode == TranscriptionMode::Streaming;
        let started = stream::start_with_audio(
            self.effective_base(),
            remote_config,
            Some(audio_path),
            session.file_name(),
            streaming,
        );
        let (handle, lines) = match started {
            Ok(pair) => pair,
            Err(err) => {
                let _ = std::fs::remove_file(session.path());
                self.notice = Some(Notice::error(
                    format!("Couldn't start recording. {err}"),
                    None,
                ));
                cx.notify();
                return;
            }
        };
        let pump_handle = handle.clone();
        self.level = 0.0;
        self.handle = Some(handle);
        self.finishing = None;
        self.meter(cx);
        self.notice = None;
        self.confirm_delete = false;
        self.confirm_audio_delete = false;
        self.undo_note = None;
        self.undo_summary = None;
        self.follow_playback = true;
        self.renaming = false;
        self.session = Some(session);
        self.lines.clear();
        self.notes.clear();
        self.editing_note = None;
        self.note_edit = None;
        self.transcript_scroll = ScrollHandle::new();
        self.summary_error = None;
        self.speaker = SpeakerFilter::All;
        self.confirm_delete = false;
        self.live_scroll = ScrollHandle::new();
        self.checking = false;
        self.viewing = None;
        self.title_input = None;
        self.live = true;
        self.started = Some(Instant::now());
        self.sync_control_window(cx);
        self.sync_tray();
        cx.notify();
        if streaming {
            pump(lines, pump_handle, cx);
        }
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.session.as_ref().map(|s| s.path().to_path_buf()) else {
            return;
        };
        let Some(handle) = self.handle.take() else {
            return;
        };
        handle.stop();
        self.close_control_window(cx);
        self.started = None;
        self.level = 0.0;
        self.notice = None;
        let meeting = meeting::read(&path).unwrap_or_default();
        let title = if meeting.title.is_empty() {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| "Meeting".to_string())
        } else {
            meeting.title.clone()
        };
        self.attach_title(&path, title, window, cx);
        if self.config.transcription_mode == TranscriptionMode::Batch {
            let echo_ranges = handle.echo_ranges();
            let base = self.effective_base();
            let remote_config = if self.local_mode() {
                None
            } else {
                Some(self.config.remote.clone())
            };
            let session_id = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default();
            match stream::start_batch(
                base,
                remote_config,
                path.clone(),
                session_id,
                echo_ranges,
            ) {
                Ok((batch_handle, lines)) => {
                    self.handle = Some(batch_handle.clone());
                    self.finishing = Some(Finishing { path });
                    self.live = true;
                    self.sync_tray();
                    cx.notify();
                    pump(lines, batch_handle, cx);
                }
                Err(err) => {
                    self.finish_meeting(path, cx);
                    self.notice = Some(Notice::error(
                        format!("Couldn't start batch transcription. {err}"),
                        None,
                    ));
                    cx.notify();
                }
            }
            return;
        }
        if handle.has_work() {
            self.handle = Some(handle);
            self.finishing = Some(Finishing { path });
            self.live = true;
            self.sync_tray();
            cx.notify();
        } else {
            self.finish_meeting(path, cx);
        }
    }

    fn finish_meeting(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.close_control_window(cx);
        self.session = None;
        self.finishing = None;
        self.handle = None;
        self.refresh_sessions(cx);
        self.notice = None;
        self.started = None;
        self.level = 0.0;
        self.live = false;
        self.sync_tray();
        self.lines.clear();
        self.summary_error = None;
        self.speaker = SpeakerFilter::All;
        self.confirm_delete = false;
        self.confirm_audio_delete = false;
        let meeting = meeting::read(&path).unwrap_or_default();
        let auto = self.config.summary.auto
            && summarize::configured(&self.config.summary)
            && summarize::has_content(&meeting)
            && meeting
                .summary
                .as_ref()
                .map(|summary| summary.markdown.trim().is_empty())
                .unwrap_or(true);
        self.route = Route::Meeting(path.clone());
        self.viewing = Some(Open { meeting });
        self.tab = Tab::Summary;
        self.renaming = false;
        self.editing_note = None;
        self.note_edit = None;
        self.transcript_scroll = ScrollHandle::new();
        if auto {
            self.generate_summary(path, cx);
        }
        cx.notify();
    }

    fn cancel_finishing(&mut self, cx: &mut Context<Self>) {
        let Some(finishing) = self.finishing.take() else {
            return;
        };
        if let Some(handle) = self.handle.take() {
            handle.cancel();
        }
        self.session = None;
        self.finish_meeting(finishing.path, cx);
    }

    fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.note_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(session_path) = self
            .session
            .as_ref()
            .map(|session| session.path().to_path_buf())
        else {
            return;
        };
        let at = self
            .started
            .map(|started| started.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        if let Err(err) = meeting::add_note(&session_path, at, &text) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.notes.push(Note { at, text });
        self.note_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn reload_meeting(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(open) = self.viewing.as_mut() {
            open.meeting = meeting::read(path).unwrap_or_default();
        }
        self.refresh_sessions(cx);
        cx.notify();
    }

    fn save_note(&mut self, path: &Path, index: usize, cx: &mut Context<Self>) {
        let Some(input) = self.note_edit.as_ref() else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if let Err(err) = meeting::update_note(path, index, &text) {
            eprintln!("note: {err:#}");
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.editing_note = None;
        self.note_edit = None;
        self.reload_meeting(path, cx);
    }

    fn delete_note(&mut self, path: &Path, index: usize, cx: &mut Context<Self>) {
        let removed = meeting::read(path)
            .ok()
            .and_then(|meeting| meeting.notes.get(index).cloned());
        if let Err(err) = meeting::remove_note(path, index) {
            eprintln!("note: {err:#}");
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.editing_note = None;
        self.note_edit = None;
        self.undo_note = removed.map(|note| UndoNote {
            path: path.to_path_buf(),
            index,
            note,
        });
        self.reload_meeting(path, cx);
    }

    fn undo_delete_note(&mut self, cx: &mut Context<Self>) {
        let Some(undo) = self.undo_note.as_ref() else {
            return;
        };
        let path = undo.path.clone();
        let index = undo.index;
        let note = undo.note.clone();
        if let Err(err) = meeting::insert_note(&path, index, note) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        if let Some(editing) = self.editing_note.as_mut() {
            if index <= *editing {
                *editing += 1;
            }
        }
        self.undo_note = None;
        self.reload_meeting(&path, cx);
    }

    fn undo_summary_replace(&mut self, cx: &mut Context<Self>) {
        let Some(undo) = self.undo_summary.as_ref() else {
            return;
        };
        let path = undo.path.clone();
        let markdown = undo.markdown.clone();
        let model = undo.model.clone().unwrap_or_default();
        if let Err(err) = meeting::write_summary(&path, &markdown, &model) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.undo_summary = None;
        self.summary_error = None;
        self.reload_meeting(&path, cx);
    }

    fn jump_to_note_time(&mut self, at: f64, cx: &mut Context<Self>) {
        if let Route::Meeting(path) = self.route.clone() {
            self.seek_to_time(&path, at, cx);
        }
        let Some(open) = self.viewing.as_ref() else {
            return;
        };
        let Some(index) = open
            .meeting
            .lines
            .iter()
            .position(|line| line.at >= at)
            .or_else(|| open.meeting.lines.len().checked_sub(1))
        else {
            return;
        };
        self.tab = Tab::Transcript;
        self.speaker = SpeakerFilter::All;
        self.transcript_scroll.scroll_to_item(index);
        cx.notify();
    }

    fn delete_meeting(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.stop_playback();
        if let Err(err) = std::fs::remove_file(path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                self.notice = Some(Notice::error(
                    format!(
                        "Couldn't delete the meeting: {}.",
                        errors::io_problem(&err)
                    ),
                    None,
                ));
                cx.notify();
                return;
            }
        }
        let _ = std::fs::remove_file(session::audio_path(path));
        self.confirm_delete = false;
        self.confirm_audio_delete = false;
        self.undo_note = None;
        self.undo_summary = None;
        self.notice = None;
        self.viewing = None;
        self.title_input = None;
        self.summary_error = None;
        self.route = Route::Meetings;
        self.live = false;
        self.refresh_sessions(cx);
        cx.notify();
    }

    fn recording_banner(&self, cx: &mut Context<Self>) -> Option<Div> {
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

    fn apply_summary_preset(
        &mut self,
        base_url: &str,
        model: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.summary.base_url = base_url.to_string();
        self.config.summary.model = model.to_string();
        self.config.save();
        let endpoint = self.config.summary.base_url.clone();
        let model = self.config.summary.model.clone();
        self.summary_endpoint
            .update(cx, |state, cx| state.set_value(endpoint, window, cx));
        self.summary_model
            .update(cx, |state, cx| state.set_value(model, window, cx));
        cx.notify();
    }

    fn select_summary_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        self.config.summary.preset = id.to_string();
        self.config.save();
        cx.notify();
    }

    fn open_summary_preset_editor(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, instructions) = match index {
            Some(index) => match self.config.summary.presets.get(index) {
                Some(preset) => (preset.name.clone(), preset.instructions.clone()),
                None => return,
            },
            None => (String::new(), String::new()),
        };
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name)
                .placeholder("e.g. Client update")
        });
        let instructions_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(instructions)
                .placeholder("Describe the sections, tone and length for the summary")
                .auto_grow(3, 8)
        });
        let focus = name_input.read(cx).focus_handle(cx);
        self.summary_preset_draft = Some(PresetDraft {
            index,
            name: name_input,
            instructions: instructions_input,
            error: None,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn save_summary_preset_editor(&mut self, cx: &mut Context<Self>) {
        let Some((index, name, instructions)) = self.summary_preset_draft.as_ref().map(|draft| {
            (
                draft.index,
                draft.name.read(cx).value().trim().to_string(),
                draft.instructions.read(cx).value().trim().to_string(),
            )
        }) else {
            return;
        };
        if name.is_empty() {
            if let Some(draft) = self.summary_preset_draft.as_mut() {
                draft.error = Some("Give the preset a name.".to_string());
            }
            cx.notify();
            return;
        }
        if instructions.is_empty() {
            if let Some(draft) = self.summary_preset_draft.as_mut() {
                draft.error = Some("Describe how the summary should be written.".to_string());
            }
            cx.notify();
            return;
        }
        let duplicate = summarize::builtin_presets()
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(&name))
            || self
                .config
                .summary
                .presets
                .iter()
                .enumerate()
                .any(|(i, preset)| Some(i) != index && preset.name.eq_ignore_ascii_case(&name));
        if duplicate {
            if let Some(draft) = self.summary_preset_draft.as_mut() {
                draft.error = Some("A preset with that name already exists.".to_string());
            }
            cx.notify();
            return;
        }
        match index {
            Some(index) if index < self.config.summary.presets.len() => {
                let preset = &mut self.config.summary.presets[index];
                preset.name = name;
                preset.instructions = instructions;
            }
            _ => {
                let Some(preset) = summarize::custom_preset(
                    &name,
                    &instructions,
                    &self.config.summary.presets,
                ) else {
                    return;
                };
                self.config.summary.preset = preset.id.clone();
                self.config.summary.presets.push(preset);
            }
        }
        self.config.save();
        self.summary_preset_draft = None;
        cx.notify();
    }

    fn delete_summary_preset(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.config.summary.presets.len() {
            return;
        }
        let removed = self.config.summary.presets.remove(index);
        if self.config.summary.preset == removed.id {
            self.config.summary.preset = DEFAULT_SUMMARY_PRESET.to_string();
        }
        if self
            .summary_preset_draft
            .as_ref()
            .and_then(|draft| draft.index)
            == Some(index)
        {
            self.summary_preset_draft = None;
        } else if let Some(draft) = self.summary_preset_draft.as_mut() {
            if let Some(current) = draft.index {
                if current > index {
                    draft.index = Some(current - 1);
                }
            }
        }
        self.config.save();
        cx.notify();
    }

    fn summary_preset_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let active = summarize::active_preset(&self.config.summary);
        let active_id = active.id.clone();
        let presets = summarize::presets(&self.config.summary);
        let weak = cx.weak_entity();
        Button::new("summary-preset-menu")
            .ghost()
            .compact()
            .flex_shrink_0()
            .dropdown_caret(true)
            .label(format!("Preset: {}", active.name))
            .tooltip("Choose how the summary is written")
            .dropdown_menu(move |mut menu, _, _| {
                for preset in &presets {
                    let id = preset.id.clone();
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(preset.name.clone())
                            .checked(preset.id == active_id)
                            .on_click(move |_, _, cx| {
                                let id = id.clone();
                                let _ = weak.update(cx, |this, cx| {
                                    this.select_summary_preset(&id, cx);
                                });
                            }),
                    );
                }
                let weak = weak.clone();
                menu.separator().item(
                    PopupMenuItem::new("Manage presets…")
                        .icon(IconName::Settings)
                        .on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.route = Route::Settings;
                                this.settings_section = SettingsSection::Summary;
                                cx.notify();
                            });
                        }),
                )
            })
            .into_any_element()
    }

    fn generate_summary(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.summary_target.is_some() {
            return;
        }
        let settings = self.config.summary.clone();
        if !summarize::configured(&settings) {
            self.summary_error = Some((
                path,
                "Set a summary endpoint and model in Settings first.".to_string(),
            ));
            cx.notify();
            return;
        }
        let meeting = match meeting::read(&path) {
            Ok(meeting) => meeting,
            Err(err) => {
                self.summary_error = Some((path, err.to_string()));
                cx.notify();
                return;
            }
        };
        if !summarize::has_content(&meeting) {
            self.summary_error = Some((
                path,
                "Nothing to summarize yet. This meeting has no transcript or notes.".to_string(),
            ));
            cx.notify();
            return;
        }
        let previous = meeting
            .summary
            .clone()
            .filter(|summary| !summary.markdown.trim().is_empty());
        self.summary_error = None;
        self.summary_target = Some(path.clone());
        cx.notify();
        let active_path = path.clone();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let markdown = summarize::summarize(&settings, &meeting)?;
                        meeting::write_summary(&path, &markdown, &settings.model)?;
                        Ok::<(), anyhow::Error>(())
                    })
                    .await;
                this.update(&mut cx, |this, cx| {
                    this.summary_target = None;
                    match result {
                        Ok(()) => {
                            this.summary_error = None;
                            if let Route::Meeting(current) = &this.route {
                                if current == &active_path {
                                    if let Some(open) = this.viewing.as_mut() {
                                        open.meeting =
                                            meeting::read(&active_path).unwrap_or_default();
                                    }
                                }
                            }
                            this.undo_summary = previous.clone().map(|previous| UndoSummary {
                                path: active_path.clone(),
                                markdown: previous.markdown,
                                model: previous.model,
                            });
                            this.refresh_sessions(cx);
                        }
                        Err(err) => {
                            this.summary_error = Some((active_path, err.to_string()));
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn visibility_changed(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.main_visible == visible {
            return;
        }
        self.main_visible = visible;
        self.sync_control_window(cx);
    }

    fn sync_control_window(&mut self, cx: &mut Context<Self>) {
        let recording = self.handle.is_some() && self.finishing.is_none();
        let show = recording && (!self.main_visible || !self.main_active);
        if show {
            self.show_control_window(cx);
        } else {
            self.close_control_window(cx);
        }
    }

    fn sync_tray(&mut self) {
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        let status = if self.finishing.is_some() {
            tray::TrayStatus::Finishing
        } else if self.handle.is_some() {
            tray::TrayStatus::Recording {
                elapsed: self
                    .started
                    .map(|started| started.elapsed().as_secs())
                    .unwrap_or(0),
            }
        } else if self.checking {
            tray::TrayStatus::Starting
        } else {
            tray::TrayStatus::Idle
        };
        tray.set_status(status);
    }

    fn watch_tray(&mut self, actions: Receiver<tray::TrayAction>, cx: &mut Context<Self>) {
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                    for action in actions.try_iter() {
                        match action {
                            tray::TrayAction::Open => {
                                let window = match this.update(&mut cx, |this, _| this.main_window)
                                {
                                    Ok(window) => window,
                                    Err(_) => return,
                                };
                                platform::restore_minimized();
                                let _ = window.update(&mut cx, |_, window, cx| {
                                    cx.activate(true);
                                    window.activate_window();
                                });
                            }
                            tray::TrayAction::Toggle => {
                                let window = match this.update(&mut cx, |this, cx| {
                                    if this.finishing.is_some() || this.checking {
                                        return None;
                                    }
                                    if this.handle.is_some() {
                                        return Some(this.main_window);
                                    }
                                    this.start(cx);
                                    None
                                }) {
                                    Ok(window) => window,
                                    Err(_) => return,
                                };
                                if let Some(window) = window {
                                    let weak = this.clone();
                                    let _ = window.update(&mut cx, |_, window, cx| {
                                        let _ = weak
                                            .update(cx, |this, cx| this.stop(window, cx));
                                    });
                                }
                            }
                            tray::TrayAction::Quit => {
                                let _ = this.update(&mut cx, |_, cx| cx.quit());
                                return;
                            }
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn show_control_window(&mut self, cx: &mut Context<Self>) {
        self.show_control_window_kind(cx, true);
    }

    fn show_control_window_kind(&mut self, cx: &mut Context<Self>, allow_layer_shell: bool) {
        if self.control_window.is_some() || self.control_opening {
            return;
        }
        self.control_opening = true;
        let main = cx.entity();
        let main_window = self.main_window;
        let use_layer_shell = cfg!(target_os = "linux")
            && allow_layer_shell
            && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
        let retry_fallback = use_layer_shell;
        let display = cx
            .primary_display()
            .or_else(|| cx.displays().into_iter().next());
        let screen_size = display
            .as_ref()
            .map(|display| display.bounds().size)
            .unwrap_or_else(|| size(px(1280.), px(800.)));
        let initial_pos = RecordingControl::clamp_bar_position(
            self.control_pos.unwrap_or_else(|| {
                point(
                    (screen_size.width - px(440.) - px(20.)).max(px(0.)),
                    px(20.),
                )
            }),
            screen_size,
        );
        // gpui-component's Linux client-decoration frame reserves 20px on each
        // side for its shadow. Non-layer floating windows still use the Root
        // wrapper, so include that padding in their outer size. The Wayland
        // layer-shell overlay is rootless, fills the output, and positions the
        // bar itself so it can be dragged inside the transparent surface.
        let frame_inset = if cfg!(target_os = "linux") { 20. } else { 0. };
        let window_size = if use_layer_shell {
            screen_size
        } else {
            size(
                px(440. + frame_inset * 2.),
                px(76. + frame_inset * 2.),
            )
        };
        let bounds = if use_layer_shell {
            Bounds::new(point(px(0.), px(0.)), screen_size)
        } else {
            let edge = px(20. - frame_inset);
            display
                .as_ref()
                .map(|display| {
                    let area = display.visible_bounds();
                    Bounds::new(
                        point(
                            area.right() - window_size.width - edge,
                            area.top() + edge,
                        ),
                        window_size,
                    )
                })
                .unwrap_or_else(|| Bounds::centered(None, window_size, cx))
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: if use_layer_shell {
                None
            } else {
                Some(TitlebarOptions {
                    title: Some("Tenca recording".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                })
            },
            window_background: if cfg!(target_os = "macos") {
                WindowBackgroundAppearance::Opaque
            } else {
                WindowBackgroundAppearance::Transparent
            },
            focus: false,
            show: true,
            kind: control_window_kind(use_layer_shell),
            is_movable: !use_layer_shell,
            app_owns_titlebar_drag: !use_layer_shell,
            is_resizable: false,
            is_minimizable: false,
            window_min_size: Some(window_size),
            app_id: Some("tenca".into()),
            window_decorations: Some(WindowDecorations::Client),
            // The overlay is never an OS-focused window, so GPUI would otherwise
            // throttle its redraws to the inactive frame interval while dragging.
            inactive_frame_interval: None,
            low_power_frame_interval: None,
            thermal_frame_interval: None,
            ..Default::default()
        };
        let handle_task: Task<Option<AnyWindowHandle>> = if use_layer_shell {
            let open = cx.open_window(options, move |window, cx| {
                let entity = cx.new(|cx| {
                    RecordingControl::new(main, main_window, true, initial_pos, cx)
                });
                let bar_rect = Bounds::new(initial_pos, size(px(440.), px(76.)));
                window.set_input_region(Some(&[bar_rect]));
                entity
            });
            cx.spawn(move |_this: WeakEntity<Self>, _cx: &mut AsyncApp| async move {
                match open.await {
                    Ok(handle) => Some(handle.into()),
                    Err(_) => None,
                }
            })
        } else {
            let open = gpui_kit::open_window(options, cx, move |window, cx| {
                #[cfg(target_os = "macos")]
                window.set_native_titlebar_visibility(false);
                #[cfg(not(target_os = "macos"))]
                let _ = window;
                cx.new(|cx| {
                    RecordingControl::new(
                        main,
                        main_window,
                        false,
                        point(px(0.), px(0.)),
                        cx,
                    )
                })
            });
            cx.spawn(move |_this: WeakEntity<Self>, _cx: &mut AsyncApp| async move {
                match open.await {
                    Ok((handle, _)) => Some(handle),
                    Err(_) => None,
                }
            })
        };
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let handle = handle_task.await;
                let keep = this
                    .update(&mut cx, |this, cx| {
                        if handle.is_none() && retry_fallback {
                            this.control_opening = false;
                            this.show_control_window_kind(cx, false);
                            return false;
                        }
                        this.control_opening = false;
                        let Some(handle) = handle else {
                            return false;
                        };
                        if this.handle.is_some()
                            && this.finishing.is_none()
                            && this.control_window.is_none()
                        {
                            this.control_window = Some(handle);
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    if let Some(handle) = handle {
                        let _ = handle.update(&mut cx, |_, window, _| window.remove_window());
                    }
                }
            }
        })
        .detach();
    }

    fn close_control_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.control_window.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    fn meter(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let mut smoothed = 0.0f32;
                let mut last = Instant::now();
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(30))
                        .await;
                    let finished = this
                        .update(&mut cx, |this, cx| {
                            if this.handle.is_none() || this.finishing.is_some() {
                                return true;
                            }
                            let now = Instant::now();
                            let dt = now
                                .duration_since(last)
                                .as_secs_f32()
                                .clamp(0.001, 0.2);
                            last = now;
                            let raw = handle.level().clamp(0.0, 1.0);
                            let tau = if raw > smoothed { 0.045 } else { 0.16 };
                            let alpha = 1.0 - (-dt / tau).exp();
                            smoothed += (raw - smoothed) * alpha;
                            this.level = smoothed;
                            this.sync_tray();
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

    fn sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.config.ui.sidebar_collapsed;
        let route = self.route.clone();
        let searching = !self.search_query.trim().is_empty();
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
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
            .border_color(border)
            .bg(cx.theme().muted.opacity(0.4))
            .px(if collapsed { px(2.) } else { px(4.) })
            .py(if collapsed { px(3.) } else { px(4.) })
            .overflow_hidden();

        let search_input = Input::new(&self.query)
            .w_full()
            .aria_label("Search meetings")
            .cleanable(true)
            .rounded_lg()
            .bg(cx.theme().muted.opacity(0.8))
            .border_color(border.opacity(0.6))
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
                .tooltip("Show sidebar")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)));
            let search_button = Button::new("sidebar-search")
                .ghost()
                .compact()
                .icon(IconName::Search)
                .tooltip(format!("Search meetings ({shortcut_search})"))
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
                .tooltip(format!("New meeting ({shortcut_new})"))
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
                .tooltip("Hide sidebar")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)));
            let brand = div()
                .h_flex()
                .items_center()
                .gap_2()
                .w_full()
                .child(brand_mark())
                .child(
                    div()
                        .v_flex()
                        .gap(px(1.))
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new("Tenca")
                                .text_xl()
                                .line_height(rems(1.75))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(foreground)
                                .truncate(),
                        )
                        .child(
                            Label::new("Meeting notebook")
                                .text_xs()
                                .text_color(muted)
                                .truncate(),
                        ),
                )
                .child(toggle);
            let new_meeting = Button::new("new-meeting-sidebar")
                .primary()
                .w_full()
                .h(px(32.))
                .rounded_lg()
                .icon(IconName::Plus)
                .label("New meeting")
                .tooltip(format!("New meeting ({shortcut_new})"))
                .on_click(cx.listener(|this, _, _, cx| this.start(cx)));
            div()
                .v_flex()
                .gap_3()
                .w_full()
                .px(px(1.))
                .pt(px(1.))
                .child(brand)
                .child(search_input)
                .child(new_meeting)
        };

        let mut nav_rows: Vec<AnyElement> = Vec::new();
        if self.handle.is_some() || self.checking || self.live {
            let live_label = if self.finishing.is_some() {
                "Finishing"
            } else if self.handle.is_some() || !self.checking {
                "Live"
            } else {
                "Starting"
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
        let count_badge = (!collapsed && meeting_count > 0).then(|| {
            div()
                .px(px(6.))
                .py(px(1.))
                .rounded_full()
                .bg(primary.opacity(0.08))
                .child(
                    Label::new(meeting_count.to_string())
                        .text_xs()
                        .text_color(muted),
                )
                .into_any_element()
        });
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
                "Meetings",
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
            .overflow_y_scroll()
            .child(div().v_flex().gap_1().w_full().children(nav_rows));

        if !collapsed {
            let entries: Vec<session::Entry> = if searching {
                self.search_results.clone()
            } else {
                self.sessions.clone()
            };
            let heading = if searching { "Search results" } else { "Recent" };
            let count_text = searching.then(|| format!("{} found", entries.len()));
            let mut library = div()
                .v_flex()
                .gap_1()
                .w_full()
                .pt(px(6.))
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
                            Label::new("No matches")
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(
                            Label::new(format!(
                                "Nothing matches “{}” in meeting titles or transcripts.",
                                self.search_query.trim()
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
                        format!("See all {} results", entries.len())
                    } else {
                        "All meetings".to_string()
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
                "Settings",
                settings_active,
                collapsed,
                settings_trailing,
                cx,
                settings_click,
            ));

        root.child(header).child(body).child(footer)
    }

    fn notice_view(&self, cx: &mut Context<Self>) -> Option<Div> {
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

    fn preparing_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let checking = self.checking;
        let title = if checking {
            "Starting meeting"
        } else {
            "Meeting did not start"
        };
        let subtitle = if checking {
            "Setting up the engine, permissions and input."
        } else {
            "The meeting is not recording."
        };
        let action: AnyElement = if checking {
            div().into_any_element()
        } else {
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("prep-back")
                        .ghost()
                        .compact()
                        .icon(IconName::X)
                        .label("Back")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.live = false;
                            this.checking = false;
                            this.notice = None;
                            this.route = Route::Meetings;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("prep-retry")
                        .primary()
                        .compact()
                        .icon(IconName::RotateCcw)
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                )
                .into_any_element()
        };
        let tip = checking.then(|| {
            card(cx)
                .p_5()
                .gap_3()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .child(icon_tile(IconName::Mic, cx))
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    Label::new("Getting ready to record")
                                        .text_base()
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    Label::new("Tenca is preparing the local engine and input devices. On a first run this can take a few minutes while the environment installs.")
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        ),
                )
                .children(
                    (self.notice.as_ref().and_then(|notice| notice.progress).is_none())
                        .then(|| progress_bar("preparing-progress", "Preparing meeting", 0.0, true, cx)),
                )
                .child(divider(cx))
                .child(
                    div()
                        .h_flex()
                        .items_start()
                        .gap_2()
                        .w_full()
                        .child(
                            Icon::new(IconName::Info)
                                .text_color(cx.theme().muted_foreground)
                                .mt(px(2.)),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Label::new("If macOS asks for Microphone or System Audio access, choose Allow. Recording starts automatically when setup finishes.")
                                    .text_sm()
                                    .line_height(rems(1.45))
                                    .text_color(cx.theme().muted_foreground),
                            ),
                        ),
                )
        });

        centered(
            column(760.)
                .child(page_heading(if checking { IconName::Mic } else { IconName::CircleAlert }, title, subtitle, action, cx))
                .child(divider(cx))
                .children(self.notice_view(cx))
                .children(tip),
        )
    }

    fn finishing_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let cancel = Button::new("cancel-finishing")
            .outline()
            .icon(IconName::X)
            .label("Cancel")
            .on_click(cx.listener(|this, _, _, cx| this.cancel_finishing(cx)));
        let batch = self.config.transcription_mode == TranscriptionMode::Batch;
        let mut transcript_rows = div().v_flex().gap_0();
        if self.lines.is_empty() {
            transcript_rows = transcript_rows.child(
                Label::new(if batch {
                    "Transcribing both channels. The transcript appears when the full recording is ready."
                } else {
                    "Waiting for the last utterances to finish transcribing."
                })
                .text_sm()
                .text_color(cx.theme().muted_foreground),
            );
        }
        for (index, line) in self.lines.iter().enumerate() {
            transcript_rows = transcript_rows.child(line_row(
                format!("finishing-line-{index}"),
                line.channel,
                line.speaker,
                line.at,
                &line.text,
                false,
                cx,
                None,
                None,
            ));
        }
        let status = card(cx)
            .p_5()
            .gap_3()
            .child(
                div()
                    .h_flex()
                    .items_start()
                    .gap_3()
                    .w_full()
                    .child(icon_tile(IconName::AudioLines, cx))
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Label::new(if batch {
                                    "Transcribing the meeting"
                                } else {
                                    "Transcription in progress"
                                })
                                    .text_base()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new(if batch {
                                    "The recording is saved. Tenca is transcribing both channels of the full meeting; the transcript appears when it finishes."
                                } else {
                                    "The recording is saved. Tenca is transcribing the remaining audio and writes each line as it finishes. You can cancel and keep the transcript so far."
                                })
                                    .text_sm()
                                    .line_height(rems(1.45))
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
            .child(progress_bar(
                "finishing-progress",
                if batch {
                    "Batch transcription"
                } else {
                    "Finishing transcription"
                },
                0.0,
                true,
                cx,
            ));
        centered(
            column(760.)
                .child(page_heading(
                    IconName::AudioLines,
                    if batch {
                        "Transcribing meeting"
                    } else {
                        "Finishing transcription"
                    },
                    if batch {
                        "The recording is saved. Preparing the full transcript now."
                    } else {
                        "The recording stopped while audio was still being transcribed."
                    },
                    cancel,
                    cx,
                ))
                .child(divider(cx))
                .child(status)
                .child(
                    div()
                        .v_flex()
                        .gap_2()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(section_label("Transcript"))
                        .child(
                            card(cx)
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .p_4()
                                .child(
                                    div()
                                        .id("finishing-transcript")
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .overflow_y_scroll()
                                        .track_scroll(&self.live_scroll)
                                        .child(transcript_rows),
                                ),
                        ),
                ),
        )
    }

    fn live_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let elapsed = self.started.map(|at| at.elapsed().as_secs_f64()).unwrap_or(0.0);
        let file = self
            .session
            .as_ref()
            .map(|session| format!("Writing {}", session.file_name()))
            .unwrap_or_default();

        let mut transcript_rows = div().v_flex().gap_0();
        if self.lines.is_empty() {
            let waiting = match self.config.transcription_mode {
                TranscriptionMode::Streaming => {
                    "Listening for speech. The first line appears a second or two after someone starts talking."
                }
                TranscriptionMode::Batch => {
                    "Recording in batch mode. The transcript appears when you stop."
                }
            };
            transcript_rows = transcript_rows.child(
                Label::new(waiting)
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        for (index, line) in self.lines.iter().enumerate() {
            transcript_rows = transcript_rows.child(line_row(
                format!("live-line-{index}"),
                line.channel,
                line.speaker,
                line.at,
                &line.text,
                false,
                cx,
                None,
                None,
            ));
        }

        let mut note_rows = div().v_flex().gap_1();
        if self.notes.is_empty() {
            note_rows = note_rows.child(
                Label::new("No notes yet. Type above and press Enter.")
                    .text_sm()
                    .text_color(cx.theme().muted_foreground),
            );
        }
        for (index, note) in self.notes.iter().enumerate() {
            note_rows = note_rows.child(live_note_row(
                format!("live-note-{index}"),
                note,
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
            .child(page_heading(IconName::Mic, "Recording", file, stop, cx))
            .child(divider(cx));

        let at_bottom = self.live_scroll.max_offset().y + self.live_scroll.offset().y <= px(24.);
        let transcript_header = div()
            .h_flex()
            .items_center()
            .gap_3()
            .w_full()
            .child(section_label("Transcript"))
            .child(div().flex_1())
            .children((!at_bottom && !self.lines.is_empty()).then(|| {
                Button::new("jump-latest")
                    .ghost()
                    .compact()
                    .label("Jump to latest")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.live_scroll.scroll_to_bottom();
                        cx.notify();
                    }))
            }));

        let panes = div()
            .h_flex()
            .items_stretch()
            .gap_6()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .v_flex()
                    .gap_3()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .h_full()
                    .child(transcript_header)
                    .child(
                        div()
                            .id("live-transcript")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.live_scroll)
                            .child(transcript_rows),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_3()
                    .w(px(280.))
                    .flex_shrink_0()
                    .min_h_0()
                    .h_full()
                    .child(section_label("Notes"))
                    .child(
                        Input::new(&self.note_input)
                            .aria_label("Add a note")
                            .cleanable(false),
                    )
                    .child(
                        div()
                            .id("live-notes")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .overflow_y_scroll()
                            .child(note_rows),
                    ),
            );

        centered(
            column(960.)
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
                                .line_height(rems(2.5))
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
                                .child(level_bar(self.level, window, cx)),
                        ),
                )
                .child(panes),
        )
    }

    fn meetings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn meeting_view(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            1 => "1 transcript line".to_string(),
            n => format!("{n} transcript lines"),
        };
        let subtitle = format!("{} · {line_label}", when(&name));
        let audio_path = session::audio_path(path);
        let has_audio = audio_path.is_file();
        let active_line = self
            .playback
            .as_ref()
            .filter(|player| player.path() == audio_path && !player.finished())
            .and_then(|player| {
                let position = player.progress() as f64 * player.duration();
                meeting::active_line(&lines, position)
            });

        let sidebar_width = if self.config.ui.sidebar_collapsed { 64. } else { 272. };
        let compact_actions = window.viewport_size().width - px(sidebar_width) < px(700.);

        let mut rows: Vec<AnyElement> = Vec::new();
        let mut active_child: Option<usize> = None;
        match self.tab {
            Tab::Transcript => {
                let visible = lines
                    .iter()
                    .enumerate()
                    .filter(|(_, line)| speaker_matches(self.speaker, line.channel, line.speaker));
                let mut any = false;
                for (index, line) in visible {
                    any = true;
                    let focus = has_audio.then(|| {
                        window
                            .use_keyed_state(
                                format!("line-focus-{name}-{index}"),
                                cx,
                                |_, cx| cx.focus_handle(),
                            )
                            .read(cx)
                            .clone()
                    });
                    let on_click: Option<
                        Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
                    > = has_audio.then(|| {
                        let seek_path = path.to_path_buf();
                        let seek_at = line.at;
                        Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.seek_to_time(&seek_path, seek_at, cx);
                        })) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>
                    });
                    if active_line == Some(index) {
                        active_child = Some(rows.len());
                    }
                    rows.push(
                        line_row(
                            format!("saved-line-{index}"),
                            line.channel,
                            line.speaker,
                            line.at,
                            &line.text,
                            active_line == Some(index),
                            cx,
                            focus,
                            on_click,
                        )
                        .into_any_element(),
                    );
                }
                if !any {
                    let message = if lines.is_empty() {
                        "No transcript in this file."
                    } else {
                        "No lines for this speaker."
                    };
                    rows.push(
                        Label::new(message)
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .into_any_element(),
                    );
                }
            }
            Tab::Notes => {
                if notes.is_empty() {
                    rows.push(
                        Label::new("No notes yet. Notes taken during a recording appear here.")
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .into_any_element(),
                    );
                }
                for (index, note) in notes.iter().enumerate() {
                    if self.editing_note == Some(index) {
                        let edit_input = self
                            .note_edit
                            .as_ref()
                            .map(|input| Input::new(input).aria_label("Note text"));
                        let save_path = path.to_path_buf();
                        rows.push(
                            div()
                                .id(format!("edit-note-{index}"))
                                .h_flex()
                                .items_center()
                                .gap_3()
                                .w_full()
                                .py(px(6.))
                                .child(
                                    Label::new(clock(note.at))
                                        .text_xs()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(div().flex_1().min_w_0().children(edit_input))
                                .child(
                                    Button::new(format!("note-save-{index}"))
                                        .compact()
                                        .icon(IconName::Check)
                                        .label("Save")
                                        .on_click(cx.listener(
                                            move |this, _, _, cx| {
                                                this.save_note(&save_path, index, cx)
                                            },
                                        )),
                                )
                                .child(
                                    Button::new(format!("note-cancel-{index}"))
                                        .ghost()
                                        .compact()
                                        .icon(IconName::X)
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.editing_note = None;
                                            this.note_edit = None;
                                            cx.notify();
                                        })),
                                )
                                .into_any_element(),
                        );
                    } else {
                        rows.push(
                            saved_note_row(
                                format!("saved-note-{index}"),
                                index,
                                note,
                                path,
                                cx,
                            )
                            .into_any_element(),
                        );
                    }
                }
            }
            Tab::Summary => {
                let generating = self.summary_target.as_deref() == Some(path);
                let error = self
                    .summary_error
                    .as_ref()
                    .filter(|(at, _)| at == path)
                    .map(|(_, message)| message.clone());
                match &summary {
                    Some(entry) if !entry.markdown.trim().is_empty() => {
                        let generate_path = path.to_path_buf();
                        let mut bar = toolbar(cx).flex_wrap();
                        if let Some(model) = entry
                            .model
                            .as_deref()
                            .map(summarize::model_display)
                            .filter(|label| !label.is_empty())
                        {
                            bar = bar.child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Icon::new(IconName::FileText)
                                            .flex_shrink_0()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .child(
                                        Label::new(format!("Generated by {model}"))
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate(),
                                    ),
                            );
                        } else {
                            bar = bar.child(div().flex_1());
                        }
                        let summary_path = path.to_path_buf();
                        bar = bar
                            .child(self.summary_preset_button(cx))
                            .child(
                                Button::new("copy-summary")
                                    .ghost()
                                    .compact()
                                    .flex_shrink_0()
                                    .icon(IconName::Copy)
                                    .label("Copy summary")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.copy_export(ExportKind::Summary, cx)
                                    })),
                            )
                            .child(
                                Button::new("save-summary")
                                    .outline()
                                    .compact()
                                    .flex_shrink_0()
                                    .icon(IconName::FileDown)
                                    .label(ExportKind::Summary.save_label())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save_export(&summary_path, ExportKind::Summary, cx)
                                    })),
                            )
                            .child(
                                Button::new("regenerate-summary")
                                    .outline()
                                    .compact()
                                    .flex_shrink_0()
                                    .icon(IconName::RotateCcw)
                                    .loading(generating)
                                    .loading_icon(IconName::LoaderCircle)
                                    .disabled(generating)
                                    .label(if generating { "Generating…" } else { "Regenerate" })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.generate_summary(generate_path.clone(), cx)
                                    })),
                            );
                        rows.push(bar.into_any_element());
                        if let Some(message) = error {
                            rows.push(
                                Label::new(message)
                                    .text_sm()
                                    .text_color(cx.theme().danger)
                                    .into_any_element(),
                            );
                        }
                        rows.push(
                            TextView::markdown("summary-markdown", entry.markdown.clone())
                                .selectable(true)
                                .scrollable(false)
                                .text_base()
                                .line_height(rems(1.45))
                                .w_full()
                                .min_w_0()
                                .pt(px(4.))
                                .into_any_element(),
                        );
                    }
                    _ => {
                        if generating {
                            rows.push(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .w_full()
                                    .pt(px(4.))
                                    .child(
                                        Spinner::new()
                                            .icon(IconName::LoaderCircle)
                                            .color(cx.theme().muted_foreground),
                                    )
                                    .child(
                                        Label::new("Generating summary…")
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .into_any_element(),
                            );
                        } else {
                            let generate_path = path.to_path_buf();
                            rows.push(
                                div()
                                    .v_flex()
                                    .items_start()
                                    .gap_3()
                                    .w_full()
                                    .pt(px(4.))
                                    .child(
                                        Label::new("No summary yet.")
                                            .text_base()
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(
                                        Label::new("Tenca can summarize the transcript and notes with the model set in Settings.")
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .child(
                                        Button::new("generate-summary")
                                            .primary()
                                            .icon(IconName::FileText)
                                            .label("Generate summary")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.generate_summary(generate_path.clone(), cx)
                                            })),
                                    )
                                    .child(self.summary_preset_button(cx))
                                    .into_any_element(),
                            );
                        }
                        if let Some(message) = error {
                            rows.push(
                                Label::new(message)
                                    .text_sm()
                                    .text_color(cx.theme().danger)
                                    .into_any_element(),
                            );
                        }
                    }
                }
            }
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
                        .icon(IconName::Check)
                        .label("Done")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.renaming = false;
                            this.refresh_sessions(cx);
                            cx.notify();
                        })),
                )
        } else {
            let mut rename = Button::new("rename")
                .ghost()
                .compact()
                .icon(IconName::Pencil)
                .accessibility_label("Rename")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.renaming = true;
                    cx.notify();
                }));
            let mut reveal = Button::new("reveal")
                .ghost()
                .compact()
                .icon(IconName::FolderOpen)
                .accessibility_label(reveal_label())
                .on_click(move |_, _, _| {
                    platform::reveal(&for_reveal);
                });
            let mut copy = Button::new("copy")
                .ghost()
                .compact()
                .icon(IconName::Copy)
                .accessibility_label("Copy")
                .on_click(move |_, _, _| {
                    if let Ok(text) = std::fs::read_to_string(&for_copy) {
                        platform::copy(&text);
                    }
                });
            let mut delete = Button::new("delete")
                .custom(danger_ghost(cx))
                .compact()
                .icon(IconName::Trash)
                .accessibility_label("Delete")
                .disabled(self.summary_target.as_deref() == Some(path))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_delete = true;
                    this.confirm_audio_delete = false;
                    cx.notify();
                }));
            if compact_actions {
                rename = rename.tooltip("Rename");
                reveal = reveal.tooltip(reveal_label());
                copy = copy.tooltip("Copy");
                delete = delete.tooltip("Delete");
            } else {
                rename = rename.label("Rename");
                reveal = reveal.label(reveal_label());
                copy = copy.label("Copy");
                delete = delete.label("Delete");
            }
            div()
                .h_flex()
                .items_center()
                .gap(if compact_actions { px(4.) } else { px(12.) })
                .w_full()
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(title_text)
                            .text_3xl()
                            .line_height(rems(2.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    ),
                )
                .child(rename)
                .child(reveal)
                .child(copy)
                .child(delete)
        };
        let heading = div()
            .h_flex()
            .items_start()
            .gap_3()
            .w_full()
            .child(page_icon(IconName::FileText, cx))
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .child(title_row)
                    .child(
                        Label::new(subtitle)
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                    ),
            );

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(heading)
            .child(divider(cx));
        let tabs_row = div().h_flex().w_full().child(tabs);

        let filter_bar = if self.tab == Tab::Transcript && !lines.is_empty() {
            let you = lines.iter().filter(|line| line.channel == 0).count();
            let mut remote_speakers: Vec<Option<usize>> = Vec::new();
            for line in &lines {
                if line.channel != 0 && !remote_speakers.contains(&line.speaker) {
                    remote_speakers.push(line.speaker);
                }
            }
            remote_speakers.sort_by_key(|speaker| speaker.map(|n| n as isize).unwrap_or(-1).max(0));
            let mut filters = vec![
                (
                    SpeakerFilter::All,
                    "speaker-all".to_string(),
                    format!("All ({})", lines.len()),
                ),
                (
                    SpeakerFilter::You,
                    "speaker-you".to_string(),
                    format!("You ({you})"),
                ),
            ];
            for speaker in remote_speakers {
                let count = lines
                    .iter()
                    .filter(|line| line.channel != 0 && line.speaker == speaker)
                    .count();
                let id = match speaker {
                    Some(number) => format!("speaker-them-{number}"),
                    None => "speaker-them".to_string(),
                };
                filters.push((
                    SpeakerFilter::Them(speaker),
                    id,
                    format!("{} ({count})", meeting::speaker_name(1, speaker)),
                ));
            }
            let mut bar = toolbar(cx)
                .child(Icon::new(IconName::ListFilter).text_color(cx.theme().muted_foreground))
                .child(
                    Label::new("Speaker")
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                );
            for (filter, id, label) in filters {
                let active = self.speaker == filter;
                let button = if active {
                    Button::new(id).outline().compact()
                } else {
                    Button::new(id).ghost().compact()
                };
                bar = bar.child(button.label(label).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.speaker = filter;
                        this.transcript_scroll = ScrollHandle::new();
                        cx.notify();
                    },
                )));
            }
            if active_line.is_some() && !self.follow_playback {
                bar = bar.child(
                    Button::new("current-line")
                        .outline()
                        .compact()
                        .icon(IconName::ArrowDown)
                        .label("Current line")
                        .tooltip("Jump to the line being played")
                        .on_click(cx.listener(|this, _, _, cx| this.follow_current_line(cx))),
                );
            }
            let transcript_path = path.to_path_buf();
            bar = bar
                .child(div().flex_1())
                .child(
                    Button::new("copy-transcript")
                        .ghost()
                        .compact()
                        .icon(IconName::Copy)
                        .label("Copy transcript")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.copy_export(ExportKind::Transcript, cx)
                        })),
                )
                .child(
                    Button::new("save-transcript")
                        .outline()
                        .compact()
                        .icon(IconName::FileDown)
                        .label(ExportKind::Transcript.save_label())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.save_export(&transcript_path, ExportKind::Transcript, cx)
                        })),
                );
            Some(bar)
        } else {
            None
        };

        let audio_card = if has_audio {
            let active = self
                .playback
                .as_ref()
                .filter(|player| player.path() == audio_path);
            let duration = active
                .map(|player| player.duration())
                .unwrap_or_else(|| playback::duration(&audio_path));
            let finished = active.is_some_and(|player| player.finished());
            let progress = active
                .map(|player| {
                    if player.finished() {
                        1.0
                    } else {
                        player.progress()
                    }
                })
                .unwrap_or(0.0);
            let paused = active.map(|player| player.is_paused()).unwrap_or(false);
            let (label, icon) = match active {
                Some(_) if finished => ("Replay", IconName::RotateCcw),
                Some(_) if paused => ("Resume", IconName::Play),
                Some(_) => ("Pause", IconName::Pause),
                None => ("Play", IconName::Play),
            };
            let play_path = path.to_path_buf();
            Some(
                card(cx)
                    .p_4()
                    .gap_3()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_3()
                            .w_full()
                            .child(icon_tile(IconName::AudioLines, cx))
                            .child(
                                div()
                                    .v_flex()
                                    .gap(px(2.))
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Label::new("Meeting audio")
                                            .text_base()
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(
                                        Label::new(format!(
                                            "WAV · 16 kHz · {}",
                                            clock(duration)
                                        ))
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                Button::new("audio-toggle")
                                    .outline()
                                    .compact()
                                    .icon(icon)
                                    .label(label)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_audio(&play_path, cx)
                                    })),
                            )
                            .child(
                                Button::new("audio-delete")
                                    .custom(danger_ghost(cx))
                                    .compact()
                                    .icon(IconName::Trash)
                                    .label("Delete audio")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.stop_playback();
                                        this.confirm_delete = false;
                                        this.confirm_audio_delete = true;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_3()
                            .w_full()
                            .child({
                                let bar_bounds = self.audio_bar_bounds.clone();
                                let bar_path = path.to_path_buf();
                                let keys_path = path.to_path_buf();
                                let keys_audio = audio_path.clone();
                                let key_duration = duration.max(0.001);
                                let fraction = progress.clamp(0.0, 1.0);
                                let scrubber_focus = window
                                    .use_keyed_state("audio-scrubber-focus", cx, |_, cx| {
                                        cx.focus_handle()
                                    })
                                    .read(cx)
                                    .clone();
                                div()
                                    .id("audio-scrubber")
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .py(px(5.))
                                    .rounded_full()
                                    .cursor_pointer()
                                    .track_focus(&scrubber_focus)
                                    .tab_index(0)
                                    .role(gpui::Role::Slider)
                                    .aria_label("Meeting audio position")
                                    .aria_value(format!(
                                        "{} of {}",
                                        clock(fraction as f64 * duration),
                                        clock(duration)
                                    ))
                                    .focus_visible(|style| {
                                        style.bg(cx.theme().muted.opacity(0.45))
                                    })
                                    .on_key_down(cx.listener(
                                        move |this, event: &KeyDownEvent, _, cx| {
                                            let key = event.keystroke.key.as_str();
                                            let current = this
                                                .playback
                                                .as_ref()
                                                .filter(|player| {
                                                    player.path() == keys_audio.as_path()
                                                })
                                                .map(|player| player.progress() as f64)
                                                .unwrap_or(0.0);
                                            let next = match key {
                                                "left" => current - 5.0 / key_duration,
                                                "right" => current + 5.0 / key_duration,
                                                "home" => 0.0,
                                                "end" => 1.0,
                                                _ => return,
                                            };
                                            cx.stop_propagation();
                                            this.seek_audio(
                                                &keys_path,
                                                next.clamp(0.0, 1.0) as f32,
                                                cx,
                                            );
                                        },
                                    ))
                                    .hover(|style| style.bg(cx.theme().muted.opacity(0.45)))
                                    .on_prepaint(move |bounds, _, _| bar_bounds.set(bounds))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            let bounds = this.audio_bar_bounds.get();
                                            let width = bounds.size.width;
                                            if width > px(0.) {
                                                let offset = (event.position.x - bounds.left())
                                                    .clamp(px(0.), width);
                                                this.seek_audio(
                                                    &bar_path,
                                                    offset / width,
                                                    cx,
                                                );
                                            }
                                        }),
                                    )
                                    .child(progress_bar(
                                        "audio-progress",
                                        "Meeting audio progress",
                                        fraction,
                                        false,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(2.))
                                            .left(relative(fraction))
                                            .ml(px(-6.))
                                            .size(px(12.))
                                            .rounded_full()
                                            .bg(cx.theme().background)
                                            .border_2()
                                            .border_color(cx.theme().primary)
                                            .shadow_sm(),
                                    )
                            })
                            .child(
                                Label::new(format!(
                                    "{} / {}",
                                    clock(progress as f64 * duration),
                                    clock(duration)
                                ))
                                .text_xs()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(cx.theme().muted_foreground),
                            ),
                    ),
            )
        } else {
            None
        };

        let delete_banner = if self.confirm_delete {
            let delete_path = path.to_path_buf();
            let delete_blocked = self.summary_target.as_deref() == Some(path);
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
                        div().flex_1().min_w_0().child(
                            Label::new("Delete this meeting? Its markdown file and recording are removed from disk.")
                                .text_sm(),
                        ),
                    )
                    .child(
                        Button::new("confirm-delete")
                            .danger()
                            .compact()
                            .icon(IconName::Trash)
                            .label("Delete")
                            .disabled(delete_blocked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_meeting(&delete_path, cx)
                            })),
                    )
                    .child(
                        Button::new("cancel-delete")
                            .ghost()
                            .compact()
                            .icon(IconName::X)
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_delete = false;
                                cx.notify();
                            })),
                    ),
            )
        } else {
            None
        };

        let audio_delete_banner = if self.confirm_audio_delete && has_audio && !self.confirm_delete {
            let audio_meeting = path.to_path_buf();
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
                        div().flex_1().min_w_0().child(
                            Label::new("Delete the meeting audio? The transcript, notes, summary and markdown stay.")
                                .text_sm(),
                        ),
                    )
                    .child(
                        Button::new("confirm-delete-audio")
                            .danger()
                            .compact()
                            .icon(IconName::Trash)
                            .label("Delete audio")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete_audio(&audio_meeting, cx)
                            })),
                    )
                    .child(
                        Button::new("cancel-delete-audio")
                            .ghost()
                            .compact()
                            .icon(IconName::X)
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_audio_delete = false;
                                cx.notify();
                            })),
                    ),
            )
        } else {
            None
        };

        let note_undo_banner = self
            .undo_note
            .as_ref()
            .filter(|undo| undo.path.as_path() == path)
            .map(|undo| {
                let snippet = undo
                    .note
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .px_4()
                    .py_2()
                    .child(Icon::new(IconName::Info).text_color(cx.theme().muted_foreground))
                    .child(
                        Label::new(format!("Note deleted: “{snippet}”"))
                            .text_sm()
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(
                        Button::new("undo-delete-note")
                            .outline()
                            .compact()
                            .label("Undo")
                            .on_click(cx.listener(|this, _, _, cx| this.undo_delete_note(cx))),
                    )
            });

        let summary_undo_banner = self
            .undo_summary
            .as_ref()
            .filter(|undo| undo.path.as_path() == path)
            .map(|_| {
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().muted)
                    .px_4()
                    .py_2()
                    .child(Icon::new(IconName::Info).text_color(cx.theme().muted_foreground))
                    .child(
                        Label::new("The previous summary was replaced.")
                            .text_sm()
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(
                        Button::new("undo-replace-summary")
                            .outline()
                            .compact()
                            .label("Undo")
                            .on_click(cx.listener(|this, _, _, cx| this.undo_summary_replace(cx))),
                    )
            });

        let playing = self.playback.as_ref().is_some_and(|player| {
            player.path() == audio_path && !player.is_paused() && !player.finished()
        });
        if self.tab == Tab::Transcript && playing && self.follow_playback {
            if let Some(child) = active_child {
                let handle = &self.transcript_scroll;
                let offset_y = handle.offset().y;
                let viewport = handle.bounds();
                let visible = handle.bounds_for_item(child).is_some_and(|bounds| {
                    bounds.top() + offset_y >= viewport.top()
                        && bounds.bottom() + offset_y <= viewport.bottom()
                });
                if !visible {
                    handle.scroll_to_item(child);
                }
            }
        }

        centered(
            column(760.)
                .children(self.recording_banner(cx))
                .children(self.notice_view(cx))
                .child(top)
                .children(audio_card)
                .child(tabs_row)
                .children(delete_banner)
                .children(audio_delete_banner)
                .children(note_undo_banner)
                .children(summary_undo_banner)
                .children(filter_bar)
                .child(
                    div()
                        .id("meeting-body")
                        .v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.transcript_scroll)
                        .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| {
                            if this.follow_playback {
                                this.follow_playback = false;
                                cx.notify();
                            }
                        }))
                        .children(rows),
                ),
        )
    }

    fn welcome_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mic = system::microphone_permission();
        let audio = system::permission();
        let checking = self.checking;
        let intro = div()
            .h_flex()
            .items_start()
            .gap_3()
            .w_full()
            .child(page_icon(IconName::AudioWaveform, cx))
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Label::new("Welcome to Tenca")
                            .text_3xl()
                            .line_height(rems(2.5))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        Label::new("Tenca records your microphone and the audio from the other apps, then writes one markdown file per meeting in Documents.")
                            .text_base()
                            .line_height(rems(1.5))
                            .text_color(cx.theme().muted_foreground),
                    ),
            );
        let permissions = card(cx)
            .p_5()
            .gap_0()
            .child(permission_row(
                "welcome-mic",
                "Microphone",
                "Your voice in the room.",
                mic,
                preflight::MIC_SETTINGS,
                cx,
            ))
            .child(divider(cx))
            .child(permission_row(
                "welcome-audio",
                "System audio",
                "The other people on a call or video.",
                audio,
                preflight::AUDIO_SETTINGS,
                cx,
            ));
        let actions = div()
            .h_flex()
            .items_center()
            .gap_3()
            .child(
                Button::new("check-permissions")
                    .loading(checking)
                    .disabled(checking)
                    .label(if checking {
                        "Checking…"
                    } else {
                        "Check permissions"
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.check_permissions(cx))),
            )
            .child(
                Button::new("continue-meetings")
                    .ghost()
                    .disabled(checking)
                    .label("Continue to meetings")
                    .on_click(cx.listener(|this, _, _, cx| this.finish_onboarding(cx))),
            );

        centered(
            column(620.)
                .child(intro)
                .child(permissions)
                .children(self.notice_view(cx))
                .child(actions)
                .child(
                    Label::new(if platform::MACOS {
                        "macOS asks the first time Tenca checks or starts a meeting."
                    } else if platform::WINDOWS {
                        "Windows grants microphone and system audio access without a prompt."
                    } else {
                        "Linux has no per-app audio permission; devices are checked when a meeting starts."
                    })
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
                ),
        )
    }

    fn about_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let version = format!("Version {}", updates::current());
        let (status, failed, action): (String, bool, AnyElement) = if !updates::supported() {
            (
                "Automatic updates are not available in this build.".to_string(),
                false,
                div().into_any_element(),
            )
        } else {
            match self.update.clone() {
            UpdateState::Idle => (
                "Check GitHub for a newer release.".to_string(),
                false,
                Button::new("check-updates")
                    .outline()
                    .compact()
                    .label("Check for updates")
                    .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx)))
                    .into_any_element(),
            ),
            UpdateState::Checking => (
                "Checking GitHub for a newer release…".to_string(),
                false,
                Button::new("checking-updates")
                    .outline()
                    .compact()
                    .loading(true)
                    .disabled(true)
                    .label("Checking…")
                    .into_any_element(),
            ),
            UpdateState::Latest => (
                "You are on the latest version.".to_string(),
                false,
                Button::new("check-updates")
                    .outline()
                    .compact()
                    .label("Check again")
                    .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx)))
                    .into_any_element(),
            ),
            UpdateState::Available(release) => (
                format!("Version {} is available.", release.version),
                false,
                Button::new("download-update")
                    .compact()
                    .label(format!("Download {}", release.version))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.download_update(release.clone(), cx)
                    }))
                    .into_any_element(),
            ),
            UpdateState::Downloading(release) => (
                format!("Downloading version {}…", release.version),
                false,
                Button::new("downloading-update")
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
                    false,
                    Button::new("apply-update")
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
                true,
                Button::new("retry-updates")
                    .outline()
                    .compact()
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
                                .text_color(cx.theme().primary)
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
                            Button::new("auto-updates-decline")
                                .ghost()
                                .compact()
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
                        Button::new("open-repo")
                            .ghost()
                            .compact()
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
                                    .text_color(if failed {
                                        cx.theme().danger
                                    } else {
                                        cx.theme().muted_foreground
                                    }),
                            ),
                    )
                    .child(action),
            )
            .child(divider(cx))
            .child(auto_updates)
    }

    fn uninstall_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
                            Button::new("cancel-uninstall")
                                .ghost()
                                .compact()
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

    fn settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = session::directory();
        let folder_label = folder.display().to_string();
        let wide = window.viewport_size().width >= px(1120.);
        let section = self.settings_section;
        let local_mode = self.local_mode();
        let engine_status = self.engine_status.clone();
        let download_speeds: HashMap<String, f64> = self
            .download_rates
            .iter()
            .map(|(model, rate)| (model.clone(), rate.speed))
            .collect();
        let selected_model = self.engine_model.read(cx).value().trim().to_string();
        let normalized_model = tenca::engine::normalize_model(&selected_model);
        let typed_blocked = self
            .engine_models
            .iter()
            .find(|model| model.id == normalized_model)
            .is_some_and(|model| {
                !self.model_cache.get(&model.id).copied().unwrap_or(false)
            });
        let apply_disabled = self.engine_applying
            || self.checking
            || self.handle.is_some()
            || selected_model.is_empty()
            || typed_blocked;
        let mode_busy = self.checking || self.engine_applying || self.handle.is_some();
        let transcription_mode = self.config.transcription_mode;

        let content: AnyElement = match section {
            SettingsSection::Transcription => {
                let engine_section: Option<AnyElement> = if local_mode {
                    if engine_status.managed {
                        let (status_text, status_color) = match &engine_status.state {
                            EngineState::Error => (
                                engine_status
                                    .error
                                    .clone()
                                    .unwrap_or_else(|| "Local engine error".to_string()),
                                cx.theme().danger,
                            ),
                            EngineState::Starting => (
                                format!("Starting: {}", engine_status.phase),
                                cx.theme().muted_foreground,
                            ),
                            EngineState::Running => {
                                let origin = if engine_status.owned {
                                    ""
                                } else {
                                    " · already running"
                                };
                                let text = if engine_status.loaded {
                                    format!("Running: {} loaded{origin}", engine_status.model)
                                } else {
                                    format!(
                                        "Running: {} (weights released){origin}",
                                        engine_status.model
                                    )
                                };
                                (text, cx.theme().foreground)
                            }
                            EngineState::Stopped => (
                                "Not running. Start a meeting to start it.".to_string(),
                                cx.theme().muted_foreground,
                            ),
                            EngineState::Remote => (String::new(), cx.theme().muted_foreground),
                        };
                        let status_icon = match &engine_status.state {
                            EngineState::Error => IconName::CircleAlert,
                            EngineState::Starting => IconName::LoaderCircle,
                            EngineState::Running => IconName::CircleCheck,
                            EngineState::Stopped | EngineState::Remote => IconName::Info,
                        };
                        let action = if engine_status.running {
                            "Apply & restart"
                        } else {
                            "Save & start"
                        };

                        let status_panel = div()
                            .v_flex()
                            .gap_2()
                            .w_full()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .w_full()
                                    .child(
                                        Icon::new(status_icon).text_color(status_color),
                                    )
                                    .child(
                                        Label::new(status_text)
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(status_color),
                                    ),
                            )
                            .children(engine_status.download.as_ref().map(|download| {
                                let speed = download_speeds
                                    .get(&engine_status.configured_model)
                                    .copied()
                                    .unwrap_or(0.0);
                                div()
                                    .v_flex()
                                    .gap_2()
                                    .w_full()
                                    .child(
                                        Label::new(format!(
                                            "Downloading model · {}",
                                            download_status(download, speed, true)
                                        ))
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                    )
                                    .child(progress_bar(
                                        "engine-download-progress",
                                        "Model download progress",
                                        download.fraction(),
                                        download.total == 0,
                                        cx,
                                    ))
                            }))
                            .child(
                                Label::new(format!(
                                    "Shared with STT Bridge · {}",
                                    engine_status.data_dir.display()
                                ))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                            );

                        let model_list = div()
                            .v_flex()
                            .w_full()
                            .children(self.engine_models.iter().enumerate().map(
                                |(index, model)| {
                                    let cached =
                                        self.model_cache.get(&model.id).copied().unwrap_or(false);
                                    let selected = cached && normalized_model == model.id;
                                    let display = if model.label.is_empty() {
                                        model.id.clone()
                                    } else {
                                        model.label.clone()
                                    };
                                    let id = model.id.clone();
                                    let tags = model.tags.join(" · ");
                                    let details = if tags.is_empty() {
                                        id.clone()
                                    } else {
                                        format!("{id} · {tags}")
                                    };
                                    let size = model.size.clone();
                                    let row_download = self.model_downloads.get(&id).cloned().or_else(
                                        || {
                                            if engine_status.configured_model == id
                                                && engine_status.download.is_some()
                                            {
                                                engine_status.download.clone()
                                            } else {
                                                None
                                            }
                                        },
                                    );
                                    let row_speed =
                                        download_speeds.get(&id).copied().unwrap_or(0.0);
                                    let in_use = (engine_status.running
                                        && engine_status.model == id)
                                        || (engine_status.configured_model == id
                                            && matches!(
                                                engine_status.state,
                                                EngineState::Starting
                                            ));
                                    let busy = self.engine_applying || self.checking;
                                    let show_download = !cached && row_download.is_none();
                                    let delete_disabled =
                                        !cached || row_download.is_some() || in_use || busy;
                                    let row_id = id.clone();
                                    let selectable = cached;
                                    let download_id = id.clone();
                                    let download_label_for_click = display.clone();
                                    let download_accessibility =
                                        format!("Download progress for {id}");
                                    let delete_id = id.clone();
                                    let delete_label_for_click = display.clone();
                                    let title_color = if cached {
                                        cx.theme().foreground
                                    } else {
                                        cx.theme().muted_foreground
                                    };
                                    let hover_bg = cx.theme().muted.opacity(0.55);
                                    let indicator_border = if selected {
                                        cx.theme().primary
                                    } else if cached {
                                        cx.theme().muted_foreground.opacity(0.55)
                                    } else {
                                        cx.theme().border
                                    };
                                    let mut row = div()
                                        .id(format!("engine-model-{index}"))
                                        .accessibility_id(format!("engine-model-{index}"))
                                        .role(gpui::Role::RadioButton)
                                        .aria_selected(selected)
                                        .aria_label(display.clone())
                                        .h_flex()
                                        .items_center()
                                        .gap_3()
                                        .w_full()
                                        .px_3()
                                        .py_3()
                                        .bg(if selected {
                                            cx.theme().primary.opacity(0.08)
                                        } else if cached {
                                            cx.theme().background
                                        } else {
                                            cx.theme().background.opacity(0.0)
                                        });
                                    if index > 0 {
                                        row = row.border_t_1().border_color(cx.theme().border);
                                    }
                                    if cached && !selected {
                                        row = row
                                            .cursor_pointer()
                                            .hover(move |style| style.bg(hover_bg));
                                    }
                                    row.on_click(cx.listener(move |this, _, window, cx| {
                                        if !selectable {
                                            return;
                                        }
                                        let row_id = row_id.clone();
                                        this.engine_model.update(cx, |state, cx| {
                                            state.set_value(row_id, window, cx);
                                        });
                                        this.notice = None;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(16.))
                                            .flex_shrink_0()
                                            .rounded_full()
                                            .border_1()
                                            .border_color(indicator_border)
                                            .children(selected.then(|| {
                                                div()
                                                    .size(px(8.))
                                                    .rounded_full()
                                                    .bg(cx.theme().primary)
                                            })),
                                    )
                                    .child(
                                        div()
                                            .v_flex()
                                            .gap_1()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                Label::new(display)
                                                    .text_sm()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(title_color),
                                            )
                                            .child(
                                                Label::new(details)
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground),
                                            )
                                            .children(row_download.as_ref().map(|download| {
                                                div()
                                                    .v_flex()
                                                    .gap_1()
                                                    .w_full()
                                                    .mt(px(2.))
                                                    .child(
                                                        Label::new(format!(
                                                            "Downloading · {}",
                                                            download_status(
                                                                download,
                                                                row_speed,
                                                                true
                                                            )
                                                        ))
                                                        .text_xs()
                                                        .text_color(
                                                            cx.theme().muted_foreground,
                                                        ),
                                                    )
                                                    .child(progress_bar(
                                                        format!("model-download-progress-{index}"),
                                                        download_accessibility.clone(),
                                                        download.fraction(),
                                                        download.total == 0,
                                                        cx,
                                                    ))
                                            })),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .flex_shrink_0()
                                            .child(
                                                Label::new(size)
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground),
                                            )
                                            .children(cached.then(|| {
                                                div()
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(
                                                        Icon::new(IconName::Check)
                                                            .size(px(14.))
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            ),
                                                    )
                                                    .child(
                                                        Label::new("Downloaded")
                                                            .text_xs()
                                                            .text_color(
                                                                cx.theme().muted_foreground,
                                                            ),
                                                    )
                                            }))
                                            .children(show_download.then(|| {
                                                let download_id = download_id.clone();
                                                let label = download_label_for_click.clone();
                                                Button::new(format!("engine-download-{index}"))
                                                    .outline()
                                                    .compact()
                                                    .label("Download")
                                                    .disabled(busy)
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.download_model(
                                                                download_id.clone(),
                                                                label.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                            }))
                                            .child(
                                                Button::new(format!("engine-delete-{index}"))
                                                    .custom(danger_ghost(cx))
                                                    .compact()
                                                    .label("Delete")
                                                    .disabled(delete_disabled)
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.delete_model_cache(
                                                                delete_id.clone(),
                                                                delete_label_for_click.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                                },
                            ));

                        Some(
                            settings_surface(cx)
                                .child(settings_group_heading(
                                    "Local engine",
                                    "Models load on demand and release their weights when idle.",
                                    cx,
                                ))
                                .child(status_panel)
                                .child(
                                    div()
                                        .v_flex()
                                        .gap_2()
                                        .w_full()
                                        .child(
                                            div()
                                                .v_flex()
                                                .gap_1()
                                                .w_full()
                                                .child(
                                                    Label::new("Available models")
                                                        .text_base()
                                                        .font_weight(FontWeight::MEDIUM),
                                                )
                                                .child(
                                                    Label::new("Downloaded models can be selected. Delete removes the cached files.")
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground),
                                                ),
                                        )
                                        .child(model_list),
                                )
                                .child(field_block(
                                    "Model or custom id",
                                    None,
                                    Input::new(&self.engine_model)
                                        .aria_label("Local engine model"),
                                    cx,
                                ))
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_3()
                                        .w_full()
                                        .child(
                                            Button::new("engine-apply")
                                                .primary()
                                                .compact()
                                                .loading(self.engine_applying)
                                                .disabled(apply_disabled)
                                                .label(action)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.apply_engine_model(cx)
                                                })),
                                        )
                                        .child(
                                            Label::new("Saved to STT Bridge's config.json.")
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground),
                                        ),
                                )
                                .into_any_element(),
                        )
                    } else {
                        Some(
                            settings_surface(cx)
                                .child(settings_group_heading(
                                    "Local engine",
                                    "STT Bridge is running outside Tenca.",
                                    cx,
                                ))
                                .child(
                                    Label::new(format!(
                                        "STT Bridge is configured for port {}. Point the endpoint at http://127.0.0.1:{}/v1 to use the local engine, or keep this port for another local server.",
                                        engine_status.port, engine_status.port
                                    ))
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                                )
                                .into_any_element(),
                        )
                    }
                } else {
                    None
                };

                let mut transcription = div()
                    .v_flex()
                    .gap_6()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .gap_3()
                            .w_full()
                            .child(settings_group_heading(
                                "Source",
                                "Choose where Tenca sends meeting audio for transcription.",
                                cx,
                            ))
                            .child(
                                div()
                                    .h_flex()
                                    .items_stretch()
                                    .gap_3()
                                    .w_full()
                                    .child(settings_option(
                                        "engine-mode-local",
                                        IconName::Laptop,
                                        "Local engine",
                                        "Runs the shared engine and model on this Mac.",
                                        local_mode,
                                        mode_busy,
                                        cx,
                                        |this, _, cx| {
                                            this.set_engine_mode(EngineMode::Local, cx)
                                        },
                                    ))
                                    .child(settings_option(
                                        "engine-mode-external",
                                        IconName::Cloud,
                                        "External endpoint",
                                        "Sends audio to a remote transcription provider.",
                                        !local_mode,
                                        mode_busy,
                                        cx,
                                        |this, _, cx| {
                                            this.set_engine_mode(EngineMode::External, cx)
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap_3()
                            .w_full()
                            .child(settings_group_heading(
                                "Mode",
                                "Pick when the transcript is written.",
                                cx,
                            ))
                            .child(
                                div()
                                    .h_flex()
                                    .items_stretch()
                                    .gap_3()
                                    .w_full()
                                    .child(settings_option(
                                        "transcription-mode-streaming",
                                        IconName::AudioWaveform,
                                        "Streaming",
                                        "Transcript lines appear while the meeting runs.",
                                        transcription_mode == TranscriptionMode::Streaming,
                                        mode_busy,
                                        cx,
                                        |this, _, cx| {
                                            this.set_transcription_mode(
                                                TranscriptionMode::Streaming,
                                                cx,
                                            )
                                        },
                                    ))
                                    .child(settings_option(
                                        "transcription-mode-batch",
                                        IconName::FileClock,
                                        "Batch",
                                        "Records both channels and transcribes when you stop.",
                                        transcription_mode == TranscriptionMode::Batch,
                                        mode_busy,
                                        cx,
                                        |this, _, cx| {
                                            this.set_transcription_mode(
                                                TranscriptionMode::Batch,
                                                cx,
                                            )
                                        },
                                    )),
                            ),
                    );

                if let Some(engine) = engine_section {
                    transcription = transcription.child(engine);
                }
                if !local_mode {
                    let provider = self.config.remote.provider;
                    let model_help = format!("Leave blank for {}.", provider.default_model());
                    transcription = transcription.child(
                        settings_surface(cx)
                            .child(settings_group_heading(
                                "External endpoint",
                                "Audio is sent to the configured HTTP provider.",
                                cx,
                            ))
                            .child(
                                div()
                                    .v_flex()
                                    .gap_2()
                                    .w_full()
                                    .child(
                                        Label::new("Provider")
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .w_full()
                                            .children(RemoteProvider::ALL.iter().copied().map(
                                                |option| {
                                                    Button::new(format!(
                                                        "remote-provider-{}",
                                                        option.slug()
                                                    ))
                                                    .outline()
                                                    .compact()
                                                    .selected(option == provider)
                                                    .toggled(option == provider)
                                                    .label(option.label())
                                                    .disabled(mode_busy)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.set_remote_provider(
                                                                option, window, cx,
                                                            )
                                                        },
                                                    ))
                                                    .into_any_element()
                                                },
                                            )),
                                    )
                                    .child(
                                        Label::new(provider.description())
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(field_block(
                                "Endpoint",
                                Some("Base URL. The provider route is added when sending."),
                                Input::new(&self.endpoint)
                                    .aria_label("Transcription endpoint"),
                                cx,
                            ))
                            .child(field_block(
                                "Model",
                                Some(model_help.as_str()),
                                Input::new(&self.remote_model)
                                    .aria_label("Transcription model"),
                                cx,
                            ))
                            .child(field_block(
                                "API key",
                                Some(if provider.needs_api_key() {
                                    "Required. Kept in config.json."
                                } else {
                                    "Optional for compatible servers. Kept in config.json."
                                }),
                                Input::new(&self.remote_key)
                                    .mask_toggle()
                                    .aria_label("Transcription API key"),
                                cx,
                            ))
                            .child(field_block(
                                "Language",
                                Some("Optional code such as es, or multi for Deepgram. Blank or auto sends no language."),
                                Input::new(&self.remote_language)
                                    .aria_label("Transcription language"),
                                cx,
                            )),
                    );
                }
                transcription.into_any_element()
            }
            SettingsSection::Summary => {
                let summary_surface = settings_surface(cx)
                    .child(settings_group_heading(
                        "Connection",
                        "Pick a preset or enter any OpenAI-compatible chat endpoint.",
                        cx,
                    ))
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
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Label::new("Quick setup")
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(
                                        Label::new("Fill the endpoint and model for a known provider.")
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(
                                        Button::new("preset-openrouter")
                                            .outline()
                                            .compact()
                                            .label("OpenRouter")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_summary_preset(
                                                    "https://openrouter.ai/api/v1",
                                                    "openai/gpt-4o-mini",
                                                    window,
                                                    cx,
                                                )
                                            })),
                                    )
                                    .child(
                                        Button::new("preset-ollama")
                                            .outline()
                                            .compact()
                                            .label("Ollama")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.apply_summary_preset(
                                                    "http://127.0.0.1:11434/v1",
                                                    "llama3.2",
                                                    window,
                                                    cx,
                                                )
                                            })),
                                    ),
                            ),
                    )
                    .child(field_block(
                        "Endpoint",
                        None,
                        Input::new(&self.summary_endpoint).aria_label("Summary endpoint"),
                        cx,
                    ))
                    .child(field_block(
                        "Model",
                        None,
                        Input::new(&self.summary_model).aria_label("Summary model"),
                        cx,
                    ))
                    .child(field_block(
                        "API key",
                        None,
                        Input::new(&self.summary_key)
                            .mask_toggle()
                            .aria_label("Summary API key"),
                        cx,
                    ))
                    .child(
                        Label::new("Saved as you type. The key is kept in config.json.")
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    );
                let active_preset = summarize::active_preset(&self.config.summary);
                let preset_items = summarize::presets(&self.config.summary);
                let primary = cx.theme().primary;
                let border_color = cx.theme().border;
                let muted = cx.theme().muted_foreground;
                let background = cx.theme().background;
                let preset_rows = preset_items
                    .iter()
                    .map(|preset| {
                        let selected = preset.id == active_preset.id;
                        let custom_index = self
                            .config
                            .summary
                            .presets
                            .iter()
                            .position(|candidate| candidate.id == preset.id);
                        let preset_id = preset.id.clone();
                        let name = preset.name.clone();
                        let instructions = preset.instructions.clone();
                        let mut row = div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .w_full()
                            .rounded_lg()
                            .border_1()
                            .border_color(if selected { primary } else { border_color })
                            .bg(if selected {
                                primary.opacity(0.07)
                            } else {
                                background
                            })
                            .p_2()
                            .child(
                                Button::new(format!("summary-preset-{}", preset.id))
                                    .ghost()
                                    .flex_1()
                                    .min_w_0()
                                    .h_auto()
                                    .min_h(px(52.))
                                    .px_2()
                                    .py_1()
                                    .selected(selected)
                                    .toggled(selected)
                                    .accessibility_label(format!("Use {}", preset.name))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_summary_preset(&preset_id, cx);
                                    }))
                                    .child(
                                        div()
                                            .v_flex()
                                            .items_start()
                                            .gap(px(2.))
                                            .w_full()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .w_full()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .child(
                                                                Label::new(name)
                                                                    .text_sm()
                                                                    .font_weight(if selected {
                                                                        FontWeight::SEMIBOLD
                                                                    } else {
                                                                        FontWeight::MEDIUM
                                                                    })
                                                                    .truncate(),
                                                            ),
                                                    )
                                                    .children(custom_index.is_some().then(|| {
                                                        Label::new("Custom")
                                                            .flex_shrink_0()
                                                            .text_xs()
                                                            .text_color(muted)
                                                    }))
                                                    .children(selected.then(|| {
                                                        Icon::new(IconName::Check)
                                                            .flex_shrink_0()
                                                            .size(px(14.))
                                                            .text_color(primary)
                                                    })),
                                            )
                                            .child(
                                                Label::new(instructions)
                                                    .text_xs()
                                                    .text_color(muted)
                                                    .w_full()
                                                    .truncate(),
                                            ),
                                    ),
                            );
                        if let Some(index) = custom_index {
                            row = row
                                .child(
                                    Button::new(format!("summary-preset-edit-{index}"))
                                        .ghost()
                                        .compact()
                                        .icon(IconName::Pencil)
                                        .accessibility_label("Edit preset")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_summary_preset_editor(Some(index), window, cx)
                                        })),
                                )
                                .child(
                                    Button::new(format!("summary-preset-delete-{index}"))
                                        .custom(danger_ghost(cx))
                                        .compact()
                                        .icon(IconName::Trash)
                                        .accessibility_label("Delete preset")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_summary_preset(index, cx)
                                        })),
                                );
                        }
                        row.into_any_element()
                    })
                    .collect::<Vec<_>>();
                let preset_editor = self.summary_preset_draft.as_ref().map(|draft| {
                    let index = draft.index;
                    let name = draft.name.clone();
                    let instructions = draft.instructions.clone();
                    let error = draft.error.clone();
                    div()
                        .v_flex()
                        .gap_3()
                        .w_full()
                        .rounded_lg()
                        .border_1()
                        .border_color(border_color)
                        .bg(background)
                        .p_3()
                        .child(
                            Label::new(if index.is_some() {
                                "Edit preset"
                            } else {
                                "New preset"
                            })
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(field_block(
                            "Name",
                            None,
                            Input::new(&name).aria_label("Summary preset name"),
                            cx,
                        ))
                        .child(field_block(
                            "Instructions",
                            Some("Shapes the summary style. Transcript, notes and language rules still apply."),
                            Textarea::new(&instructions)
                                .aria_label("Summary preset instructions")
                                .w_full(),
                            cx,
                        ))
                        .children(error.map(|message| {
                            Label::new(message)
                                .text_sm()
                                .text_color(cx.theme().danger)
                        }))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .w_full()
                                .child(
                                    Button::new("summary-preset-save")
                                        .primary()
                                        .compact()
                                        .label(if index.is_some() {
                                            "Save changes"
                                        } else {
                                            "Create preset"
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.save_summary_preset_editor(cx)
                                        })),
                                )
                                .child(
                                    Button::new("summary-preset-cancel")
                                        .ghost()
                                        .compact()
                                        .label("Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.summary_preset_draft = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element()
                });
                let mut presets_surface = settings_surface(cx)
                    .child(settings_group_heading(
                        "Summary preset",
                        "Choose how summaries are written, or create a custom style.",
                        cx,
                    ))
                    .child(div().v_flex().gap_2().w_full().children(preset_rows))
                    .children(preset_editor);
                if self.summary_preset_draft.is_none() {
                    presets_surface = presets_surface.child(
                        Button::new("summary-preset-new")
                            .outline()
                            .compact()
                            .icon(IconName::Plus)
                            .label("New preset")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_summary_preset_editor(None, window, cx)
                            })),
                    );
                }
                let automation = settings_surface(cx).child(
                    div()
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
                                    Label::new("Summarize when a recording stops")
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    Label::new("Creates a summary automatically after each meeting.")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .child(
                            Switch::new("auto-summary")
                                .checked(self.config.summary.auto)
                                .accessibility_label("Summarize when a recording stops")
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.config.summary.auto = *checked;
                                    this.config.save();
                                    cx.notify();
                                })),
                        ),
                );
                div()
                    .v_flex()
                    .gap_5()
                    .w_full()
                    .child(summary_surface)
                    .child(presets_surface)
                    .child(automation)
                    .into_any_element()
            }
            SettingsSection::Recordings => settings_surface(cx)
                .child(settings_group_heading(
                    "Meeting folder",
                    "One markdown file per meeting, named by start time. Audio is saved beside it.",
                    cx,
                ))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .rounded_md()
                                .border_1()
                                .border_color(cx.theme().border)
                                .bg(cx.theme().background)
                                .px_3()
                                .py_2()
                                .child(
                                    Label::new(folder_label)
                                        .text_sm()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_color(cx.theme().foreground),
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
                                    platform::open(&folder);
                                }),
                        ),
                )
                .into_any_element(),
            SettingsSection::App => div()
                .v_flex()
                .gap_5()
                .w_full()
                .child(self.about_card(cx))
                .child(self.uninstall_card(cx))
                .into_any_element(),
        };

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading(
                IconName::Settings,
                "Settings",
                "Configure how Tenca transcribes, summarizes and stores meetings.",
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
                        .overflow_y_scroll()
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
                        .overflow_y_scroll()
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

fn brand_mark() -> Img {
    img(TENCA_ICON_ASSET)
        .size(px(40.))
        .flex_shrink_0()
}

fn sidebar_nav_row(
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
                    div()
                        .w(px(3.))
                        .h(px(18.))
                        .rounded_full()
                        .bg(if active {
                            primary
                        } else {
                            primary.opacity(0.0)
                        }),
                )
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

fn meeting_context_menu(
    entry: session::Entry,
    delete_disabled: bool,
    weak: WeakEntity<Tenca>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _window, _cx| {
        let open_entry = entry.clone();
        let open_weak = weak.clone();
        let rename_entry = entry.clone();
        let rename_weak = weak.clone();
        let reveal_path = entry.path.clone();
        let copy_path = entry.path.clone();
        let delete_entry = entry.clone();
        let delete_weak = weak.clone();
        menu.item(
            PopupMenuItem::new("Open")
                .icon(IconName::FileText)
                .on_click(move |_, window, cx| {
                    let entry = open_entry.clone();
                    let _ = open_weak.update(cx, |this, cx| this.open(entry, window, cx));
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("Rename")
                .icon(IconName::Pencil)
                .on_click(move |_, window, cx| {
                    let entry = rename_entry.clone();
                    let _ = rename_weak.update(cx, |this, cx| {
                        this.rename_entry(entry, window, cx);
                    });
                }),
        )
        .item(
            PopupMenuItem::new(reveal_label())
                .icon(IconName::FolderOpen)
                .on_click(move |_, _, _| platform::reveal(&reveal_path)),
        )
        .item(
            PopupMenuItem::new("Copy")
                .icon(IconName::Copy)
                .on_click(move |_, _, _| {
                    if let Ok(text) = std::fs::read_to_string(&copy_path) {
                        platform::copy(&text);
                    }
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new("Delete")
                .icon(IconName::Trash)
                .danger()
                .disabled(delete_disabled)
                .on_click(move |_, window, cx| {
                    let entry = delete_entry.clone();
                    let _ = delete_weak.update(cx, |this, cx| {
                        this.request_delete_entry(entry, window, cx);
                    });
                }),
        )
    }
}

fn sidebar_library_row(
    entry: &session::Entry,
    active: bool,
    cx: &mut Context<Tenca>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let primary = cx.theme().primary;
    let foreground = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let title = title_of(entry);
    let date = when(&entry.name);
    let mut button = Button::new(format!("recent-{}", entry.name))
        .ghost()
        .w_full()
        .h(px(52.))
        .px_2()
        .rounded_lg()
        .selected(active)
        .accessibility_label(title.clone())
        .on_click(on_click);
    if active {
        button = button.bg(primary.opacity(0.09));
    }
    button.child(
        div()
            .h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .w(px(3.))
                    .h(px(26.))
                    .rounded_full()
                    .bg(if active {
                        primary
                    } else {
                        primary.opacity(0.0)
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .w(px(30.))
                    .h(px(30.))
                    .flex_shrink_0()
                    .rounded_md()
                    .bg(if active {
                        primary.opacity(0.12)
                    } else {
                        muted.opacity(0.12)
                    })
                    .child(
                        Icon::new(IconName::FileText)
                            .size(px(15.))
                            .text_color(if active { primary } else { muted }),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(1.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        Label::new(title)
                            .text_sm()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(foreground)
                            .truncate(),
                    )
                    .child(
                        Label::new(date)
                            .text_xs()
                            .text_color(muted)
                            .truncate(),
                    ),
            ),
    )
}

fn card(cx: &mut Context<Tenca>) -> Div {
    div()
        .v_flex()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
}

fn divider(cx: &mut Context<Tenca>) -> Div {
    div().w_full().h(px(1.)).bg(cx.theme().border)
}

fn icon_tile(icon: IconName, cx: &mut Context<Tenca>) -> Div {
    div()
        .h_flex()
        .items_center()
        .justify_center()
        .w(px(32.))
        .h(px(32.))
        .flex_shrink_0()
        .rounded_md()
        .bg(cx.theme().muted)
        .child(Icon::new(icon).text_color(cx.theme().muted_foreground))
}

fn reveal_label() -> &'static str {
    if platform::MACOS {
        "Reveal in Finder"
    } else if platform::WINDOWS {
        "Show in File Explorer"
    } else {
        "Show in Folder"
    }
}

fn danger_ghost(cx: &mut Context<Tenca>) -> ButtonCustomVariant {
    let danger = cx.theme().danger;
    ButtonCustomVariant::new(cx)
        .foreground(danger)
        .hover_foreground(danger)
        .hover(danger.opacity(0.12))
        .active(danger.opacity(0.18))
}

fn toolbar(cx: &mut Context<Tenca>) -> Div {
    div()
        .h_flex()
        .items_center()
        .gap_2()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted.opacity(0.35))
        .px_3()
        .py_2()
}

fn column(width: f32) -> Div {
    div()
        .v_flex()
        .gap_5()
        .w_full()
        .max_w(px(width))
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

fn settings_section_header(
    icon: IconName,
    title: &'static str,
    subtitle: &'static str,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .h_flex()
        .items_start()
        .gap_3()
        .w_full()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_center()
                .size(px(42.))
                .flex_shrink_0()
                .rounded_lg()
                .bg(cx.theme().primary.opacity(0.08))
                .child(Icon::new(icon).text_color(cx.theme().primary)),
        )
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(title)
                        .text_2xl()
                        .line_height(rems(2.1))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    Label::new(subtitle)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
}

fn settings_surface(cx: &mut Context<Tenca>) -> Div {
    div()
        .v_flex()
        .gap_4()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted.opacity(0.4))
        .p_4()
}

fn settings_group_heading(
    title: &'static str,
    detail: &'static str,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .v_flex()
        .gap_1()
        .w_full()
        .child(
            Label::new(title)
                .text_base()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            Label::new(detail)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
}

fn settings_option(
    id: &'static str,
    icon: IconName,
    title: &'static str,
    detail: &'static str,
    selected: bool,
    disabled: bool,
    cx: &mut Context<Tenca>,
    on_click: impl Fn(&mut Tenca, &mut Window, &mut Context<Tenca>) + 'static,
) -> impl IntoElement {
    let background = if selected {
        cx.theme().primary.opacity(0.07)
    } else {
        cx.theme().background
    };
    let border = if selected {
        cx.theme().primary
    } else {
        cx.theme().border
    };
    let icon_background = if selected {
        cx.theme().primary.opacity(0.12)
    } else {
        cx.theme().muted
    };
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    Button::new(id)
        .ghost()
        .flex_1()
        .min_w_0()
        .h(px(100.))
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .bg(background)
        .selected(selected)
        .toggled(selected)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }))
        .child(
            div()
                .v_flex()
                .gap_2()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .w_full()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(30.))
                                        .flex_shrink_0()
                                        .rounded_md()
                                        .bg(icon_background)
                                        .child(Icon::new(icon).text_color(icon_color)),
                                )
                                .child(
                                    Label::new(title)
                                        .text_base()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(cx.theme().foreground),
                                ),
                        )
                        .children(selected.then(|| {
                            Icon::new(IconName::Check).text_color(cx.theme().primary)
                        })),
                )
                .child(
                    Label::new(detail)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
}

fn page_icon(icon: IconName, cx: &mut Context<Tenca>) -> Div {
    div()
        .h_flex()
        .items_center()
        .justify_center()
        .size(px(42.))
        .flex_shrink_0()
        .rounded_lg()
        .bg(cx.theme().primary.opacity(0.09))
        .border_1()
        .border_color(cx.theme().primary.opacity(0.10))
        .child(
            Icon::new(icon)
                .size(px(20.))
                .text_color(cx.theme().primary),
        )
}

fn page_heading(
    icon: IconName,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: impl IntoElement,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .h_flex()
        .items_start()
        .justify_between()
        .gap_4()
        .w_full()
        .child(
            div()
                .h_flex()
                .items_start()
                .gap_3()
                .flex_1()
                .min_w_0()
                .child(page_icon(icon, cx))
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new(title)
                                .text_3xl()
                                .line_height(rems(2.5))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            Label::new(subtitle)
                                .text_sm()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
        )
        .child(div().flex_shrink_0().child(actions))
}

fn update_available_banner(release: &updates::Release, cx: &mut Context<Tenca>) -> Div {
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

fn update_consent_banner(cx: &mut Context<Tenca>) -> Div {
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

fn notice_banner(notice: &Notice, cx: &mut Context<Tenca>) -> Div {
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

fn permission_row(
    id: &'static str,
    name: &'static str,
    detail: &'static str,
    state: Permission,
    url: Option<&'static str>,
    cx: &mut Context<Tenca>,
) -> Div {
    let (label, color) = match state {
        Permission::Authorized => ("Allowed", cx.theme().foreground),
        Permission::Denied => ("Off in System Settings", cx.theme().danger),
        Permission::Unknown => ("Not granted yet", cx.theme().muted_foreground),
    };
    div()
        .h_flex()
        .items_center()
        .gap_4()
        .w_full()
        .py(px(14.))
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(name)
                        .text_base()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    Label::new(detail)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .child(Label::new(label).text_xs().text_color(color))
        .children(url.map(|url| {
            Button::new(id)
                .outline()
                .compact()
                .label("Open Settings")
                .on_click(move |_, _, _| {
                    platform::open(url);
                })
        }))
}

fn line_row(
    id: String,
    channel: usize,
    speaker: Option<usize>,
    at: f64,
    text: &str,
    active: bool,
    cx: &mut Context<Tenca>,
    focus: Option<FocusHandle>,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
) -> impl IntoElement {
    let who = meeting::speaker_name(channel, speaker);
    let row_bg = if active {
        cx.theme().primary.opacity(0.08)
    } else {
        cx.theme().background
    };
    let time_color = if active {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut row = div()
        .id(id)
        .h_flex()
        .items_start()
        .gap_3()
        .w_full()
        .mx(px(-8.))
        .px(px(8.))
        .py(px(6.))
        .rounded_md()
        .bg(row_bg);
    if let (Some(focus), Some(on_click)) = (focus, on_click) {
        row = row
            .track_focus(&focus)
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(|style| style.bg(cx.theme().muted.opacity(0.6)))
            .hover(|style| style.bg(cx.theme().muted.opacity(0.5)))
            .on_click(on_click);
    }
    row.child(
        div().w(px(44.)).flex_shrink_0().child(
            Label::new(clock(at))
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(time_color),
        ),
    )
    .child(
        div().w(px(44.)).flex_shrink_0().child(
            Label::new(who)
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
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

fn field_block(
    label: &str,
    help: Option<&str>,
    input: impl IntoElement,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .v_flex()
        .gap(px(6.))
        .w_full()
        .child(
            Label::new(label.to_string())
                .text_sm()
                .font_weight(FontWeight::MEDIUM),
        )
        .child(input)
        .children(help.map(|text| {
            Label::new(text.to_string())
                .text_xs()
                .text_color(cx.theme().muted_foreground)
        }))
}

fn section_label(text: impl Into<SharedString>) -> Label {
    Label::new(text)
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
}

fn live_note_row(id: String, note: &Note, cx: &mut Context<Tenca>) -> impl IntoElement {
    div()
        .id(id)
        .v_flex()
        .gap(px(2.))
        .w_full()
        .py(px(4.))
        .child(
            Label::new(clock(note.at))
                .text_xs()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            Label::new(note.text.clone())
                .text_sm()
                .line_height(rems(1.4)),
        )
}

fn saved_note_row(
    id: String,
    index: usize,
    note: &Note,
    path: &Path,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    let jump_at = note.at;
    let delete_path = path.to_path_buf();
    div()
        .id(id)
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .py(px(6.))
        .child(
            Button::new(format!("note-jump-{index}"))
                .ghost()
                .compact()
                .label(clock(note.at))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.jump_to_note_time(jump_at, cx)
                })),
        )
        .child(
            div().flex_1().min_w_0().child(
                Label::new(note.text.clone())
                    .text_base()
                    .line_height(rems(1.5)),
            ),
        )
        .child(
            Button::new(format!("note-edit-{index}"))
                .ghost()
                .compact()
                .icon(IconName::SquarePen)
                .label("Edit")
                .on_click(cx.listener(move |this, _, window, cx| {
                    let text = this
                        .viewing
                        .as_ref()
                        .and_then(|open| open.meeting.notes.get(index))
                        .map(|note| note.text.clone())
                        .unwrap_or_default();
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                    this.note_edit = Some(input);
                    this.editing_note = Some(index);
                    cx.notify();
                })),
        )
        .child(
            Button::new(format!("note-delete-{index}"))
                .custom(danger_ghost(cx))
                .compact()
                .icon(IconName::Trash)
                .label("Delete")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.delete_note(&delete_path, index, cx)
                })),
        )
}

fn pump(lines: Receiver<Line>, handle: Handle, cx: &mut Context<Tenca>) {
    cx.spawn(|this: WeakEntity<Tenca>, cx: &mut AsyncApp| {
        let mut cx = cx.clone();
        async move {
            loop {
                match lines.recv_timeout(Duration::from_millis(150)) {
                    Ok(line) => {
                        let updated = this.update(&mut cx, |this, cx| {
                            if this.session.is_none() {
                                return;
                            }
                            if let Some(session) = this.session.as_mut() {
                                if let Err(err) =
                                    session.append(line.channel, line.speaker, line.at, &line.text)
                                {
                                    eprintln!("session: {err:#}");
                                    this.notice = Some(Notice::error(err.to_string(), None));
                                }
                            }
                            this.lines.push(line);
                            if this.live_scroll.max_offset().y + this.live_scroll.offset().y
                                <= px(24.)
                            {
                                this.live_scroll.scroll_to_bottom();
                            }
                            cx.notify();
                        });
                        handle.line_consumed();
                        if updated.is_err() {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        let error = handle.error();
                        let _ = this.update(&mut cx, |this, cx| {
                            if let Some(finishing) = this.finishing.take() {
                                this.finish_meeting(finishing.path, cx);
                                if let Some(message) = error {
                                    this.notice = Some(Notice::error(
                                        format!("Transcription failed. {message}"),
                                        None,
                                    ));
                                    cx.notify();
                                }
                            }
                        });
                        break;
                    }
                }
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
            }
        }
    })
    .detach();
}

impl Drop for Tenca {
    fn drop(&mut self) {
        self.engine.shutdown();
    }
}

impl Render for Tenca {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let route = self.route.clone();
        let root = div()
            .id("root")
            .key_context("Tenca")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &NewMeeting, _, cx| {
                if !matches!(this.route, Route::Welcome) {
                    this.start(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &StopRecording, window, cx| {
                if this.finishing.is_some() {
                    this.cancel_finishing(cx);
                } else if this.handle.is_some() {
                    this.stop(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowMeetings, _, cx| {
                if !matches!(this.route, Route::Welcome) {
                    if this.finishing.is_some() {
                        this.live = true;
                        cx.notify();
                        return;
                    }
                    this.stop_playback();
                    this.route = Route::Meetings;
                    this.live = false;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, _, cx| {
                if !matches!(this.route, Route::Welcome) {
                    if this.finishing.is_some() {
                        this.live = true;
                        cx.notify();
                        return;
                    }
                    this.stop_playback();
                    this.route = Route::Settings;
                    this.live = false;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ShowLive, _, cx| {
                if this.handle.is_some() || this.checking || this.live {
                    this.live = true;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if matches!(this.route, Route::Welcome) {
                    return;
                }
                if this.config.ui.sidebar_collapsed {
                    this.config.ui.sidebar_collapsed = false;
                    this.config.save();
                }
                let handle = this.query.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
                cx.notify();
            }))
            .v_flex()
            .size_full()
            .child(TitleBar::new());

        if matches!(route, Route::Welcome) {
            return root.child(self.welcome_view(cx)).into_any_element();
        }

        let sidebar = self.sidebar(window, cx);
        let body = if self.finishing.is_some() {
            self.finishing_view(cx).into_any_element()
        } else if self.live && self.handle.is_some() {
            self.live_view(window, cx).into_any_element()
        } else if self.live {
            self.preparing_view(cx).into_any_element()
        } else {
            match route {
                Route::Welcome => unreachable!(),
                Route::Meetings => self.meetings_view(window, cx).into_any_element(),
                Route::Meeting(path) => self.meeting_view(&path, window, cx).into_any_element(),
                Route::Settings => self.settings_view(window, cx).into_any_element(),
            }
        };

        root.child(
            div()
                .h_flex()
                .flex_1()
                .min_h_0()
                .child(sidebar)
                .child(body),
        )
        .into_any_element()
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    tenca::platform::install_desktop_entry();
    tenca::legacy::migrate();
    let Some(_instance) = tenca::single::acquire() else {
        tenca::single::activate_existing();
        return;
    };
    gpui_kit::application()
        .with_assets(TencaAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            #[cfg(target_os = "macos")]
            cx.bind_keys([
                KeyBinding::new("cmd-n", NewMeeting, None),
                KeyBinding::new("cmd-.", StopRecording, None),
                KeyBinding::new("cmd-1", ShowMeetings, None),
                KeyBinding::new("cmd-2", ShowLive, None),
                KeyBinding::new("cmd-,", ShowSettings, None),
                KeyBinding::new("cmd-b", ToggleSidebar, None),
                KeyBinding::new("cmd-k", FocusSearch, None),
            ]);
            #[cfg(not(target_os = "macos"))]
            cx.bind_keys([
                KeyBinding::new("ctrl-n", NewMeeting, None),
                KeyBinding::new("ctrl-.", StopRecording, None),
                KeyBinding::new("ctrl-1", ShowMeetings, None),
                KeyBinding::new("ctrl-2", ShowLive, None),
                KeyBinding::new("ctrl-,", ShowSettings, None),
                KeyBinding::new("ctrl-b", ToggleSidebar, None),
                KeyBinding::new("ctrl-k", FocusSearch, None),
            ]);
            let mut titlebar = TitleBar::title_bar_options();
            titlebar.title = Some("Tenca".into());
            #[cfg(target_os = "linux")]
            let icon = tenca::platform::window_icon();
            #[cfg(not(target_os = "linux"))]
            let icon = None;
            let options = WindowOptions {
                window_min_size: Some(size(px(820.), px(560.))),
                titlebar: Some(titlebar),
                app_id: Some("tenca".into()),
                icon,
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let view = cx.new(|cx| Tenca::new(window, cx));
                let observer = view.clone();
                let visibility = window.observe_window_visibility(move |visibility, _window, cx| {
                    let mut hidden = !visibility.is_visible();
                    // macOS also reports a covered window as hidden; only a
                    // minimized window counts there.
                    if cfg!(target_os = "macos") {
                        hidden = hidden && platform::minimized();
                    }
                    observer.update(cx, |this, cx| this.visibility_changed(!hidden, cx));
                });
                view.update(cx, |this, _| this._visibility = Some(visibility));
                let activation = view.update(cx, |this, cx| {
                    this.main_active = window.is_window_active();
                    cx.observe_window_activation(window, |this, window, cx| {
                        this.main_active = window.is_window_active();
                        this.sync_control_window(cx);
                    })
                });
                view.update(cx, |this, _| this._activation = Some(activation));
                if std::env::var("TENCA_AUTOSTART").is_ok() {
                    view.update(cx, |this, cx| this.autostart(cx));
                }
                view
            })
            .detach_and_log_err(cx);
        });
}
