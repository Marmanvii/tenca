//! Application state, logic and view modules for the Tenca binary.

pub(crate) mod assets;
pub(crate) mod chat;
pub(crate) mod control;
pub(crate) mod engine_ctl;
pub(crate) mod export_actions;
pub(crate) mod init;
pub(crate) mod library;
pub(crate) mod live_transcript;
pub(crate) mod meters;
pub(crate) mod notes;
pub(crate) mod onboarding;
pub(crate) mod playback_ctl;
pub(crate) mod prelude;
pub(crate) mod recording;
pub(crate) mod summary;
pub(crate) mod summary_model_list;
pub(crate) mod theme;
pub(crate) mod uninstall_action;
pub(crate) mod updates_ui;
pub(crate) mod util;
pub(crate) mod views;
pub(crate) mod window;

use crate::app::live_transcript::LiveTranscript;
use crate::app::meters::AudioMeters;
use crate::app::prelude::*;
use crate::app::summary_model_list::SummaryModelList;
use crate::app::util::DownloadRate;
use crate::app::views::live::LiveNotesCache;
use crate::app::views::sidebar::SidebarCache;
use tenca::tr;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const COUNT_PULSE_DURATION: Duration = Duration::from_millis(320);

static NEXT_TOAST_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) fn next_toast_id() -> u64 {
    NEXT_TOAST_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, PartialEq, Hash)]
pub(crate) enum Route {
    Welcome,
    Meetings,
    Meeting(PathBuf),
    Settings,
}

#[derive(Clone)]
pub(crate) enum UpdateState {
    Idle,
    Checking,
    Latest,
    Available(updates::Release),
    Downloading(updates::Release),
    Ready(PathBuf, String),
    Failed(NoticeMessage),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SpeakerFilter {
    All,
    You,
    Them(Option<usize>),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum MeetingsFilter {
    All,
    SummaryReady,
    NoSummary,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum MeetingsSort {
    Newest,
    Oldest,
}

pub(crate) fn speaker_matches(
    filter: SpeakerFilter,
    channel: usize,
    speaker: Option<usize>,
) -> bool {
    match filter {
        SpeakerFilter::All => true,
        SpeakerFilter::You => channel == 0,
        SpeakerFilter::Them(_) if channel == 0 => false,
        SpeakerFilter::Them(label) => speaker == label,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tab {
    Transcript,
    Notes,
    Summary,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SettingsSection {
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

    fn label(self) -> String {
        match self {
            Self::Transcription => tr!("Transcription"),
            Self::Summary => tr!("Summary and chat"),
            Self::Recordings => tr!("Recordings"),
            Self::App => tr!("App"),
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
pub(crate) enum NoticeKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Clone)]
pub(crate) enum NoticeArg {
    Text(String),
    Key(&'static str),
}

impl NoticeArg {
    pub(crate) fn key(key: &'static str) -> Self {
        Self::Key(key)
    }

    fn render(&self) -> String {
        match self {
            Self::Text(value) => value.clone(),
            Self::Key(key) => tenca::i18n::t(key),
        }
    }
}

impl From<String> for NoticeArg {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for NoticeArg {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

#[derive(Clone)]
pub(crate) enum NoticeMessage {
    Text(String),
    Key {
        key: &'static str,
        args: Vec<(&'static str, NoticeArg)>,
    },
}

impl NoticeMessage {
    pub(crate) fn text(message: impl Into<String>) -> Self {
        Self::Text(message.into())
    }

    pub(crate) fn key(key: &'static str) -> Self {
        Self::Key {
            key,
            args: Vec::new(),
        }
    }

    pub(crate) fn args(key: &'static str, args: &[(&'static str, NoticeArg)]) -> Self {
        Self::Key {
            key,
            args: args.to_vec(),
        }
    }

    pub(crate) fn render(&self) -> String {
        match self {
            Self::Text(message) => message.clone(),
            Self::Key { key, args } => {
                if args.is_empty() {
                    tenca::i18n::t(key)
                } else {
                    let rendered: Vec<(&str, String)> = args
                        .iter()
                        .map(|(name, value)| (*name, value.render()))
                        .collect();
                    tenca::i18n::t_args(key, &rendered)
                }
            }
        }
    }

    pub(crate) fn is_key(&self, expected: &str) -> bool {
        matches!(self, Self::Key { key, .. } if *key == expected)
    }
}

pub(crate) struct Notice {
    id: u64,
    kind: NoticeKind,
    message: NoticeMessage,
    fix: Option<&'static str>,
    progress: Option<f32>,
}

impl Notice {
    fn info(message: impl Into<String>) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Info,
            message: NoticeMessage::text(message),
            fix: None,
            progress: None,
        }
    }

    fn error(message: impl Into<String>, fix: Option<&'static str>) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Error,
            message: NoticeMessage::text(message),
            fix,
            progress: None,
        }
    }

    fn info_key(key: &'static str) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Info,
            message: NoticeMessage::key(key),
            fix: None,
            progress: None,
        }
    }

    fn info_args(key: &'static str, args: &[(&'static str, NoticeArg)]) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Info,
            message: NoticeMessage::args(key, args),
            fix: None,
            progress: None,
        }
    }

    fn success_key(key: &'static str) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Success,
            message: NoticeMessage::key(key),
            fix: None,
            progress: None,
        }
    }

    fn success_args(key: &'static str, args: &[(&'static str, NoticeArg)]) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Success,
            message: NoticeMessage::args(key, args),
            fix: None,
            progress: None,
        }
    }

    fn warning_key(key: &'static str) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Warning,
            message: NoticeMessage::key(key),
            fix: None,
            progress: None,
        }
    }

    fn error_key(key: &'static str, fix: Option<&'static str>) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Error,
            message: NoticeMessage::key(key),
            fix,
            progress: None,
        }
    }

    fn error_args(
        key: &'static str,
        args: &[(&'static str, NoticeArg)],
        fix: Option<&'static str>,
    ) -> Self {
        Self {
            id: next_toast_id(),
            kind: NoticeKind::Error,
            message: NoticeMessage::args(key, args),
            fix,
            progress: None,
        }
    }

    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    pub(crate) fn timeout(&self) -> Option<Duration> {
        if self.progress.is_some() || self.fix.is_some() {
            return None;
        }
        let message = self.message.render();
        if message.ends_with('…') {
            return None;
        }
        Some(match self.kind {
            NoticeKind::Success => Duration::from_secs(4),
            NoticeKind::Info => Duration::from_secs(5),
            NoticeKind::Warning => Duration::from_secs(6),
            NoticeKind::Error => Duration::from_secs(8),
        })
    }
}

pub(crate) struct Open {
    meeting: Meeting,
}

pub(crate) struct Finishing {
    path: PathBuf,
}

pub(crate) struct UndoNote {
    id: u64,
    path: PathBuf,
    index: usize,
    note: Note,
}

pub(crate) struct UndoSummary {
    id: u64,
    path: PathBuf,
    markdown: String,
    model: Option<String>,
    summary_language: Option<String>,
}

#[derive(Clone)]
pub(crate) struct ChatPending {
    pub(crate) path: PathBuf,
    pub(crate) question: String,
    pub(crate) answer: String,
}

#[derive(Clone)]
pub(crate) enum ChatFailureKind {
    Llm(llm::LlmError),
    Message(String),
}

#[derive(Clone)]
pub(crate) struct ChatFailure {
    pub(crate) path: PathBuf,
    pub(crate) question: String,
    pub(crate) kind: ChatFailureKind,
}

#[derive(Clone)]
pub(crate) struct LiveChatPending {
    pub(crate) id: u64,
    pub(crate) question: String,
    pub(crate) answer: String,
}

#[derive(Clone)]
pub(crate) struct LiveChatFailure {
    pub(crate) question: String,
    pub(crate) kind: ChatFailureKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Copied {
    Markdown,
    Transcript,
    Summary,
}

#[derive(Clone)]
pub(crate) struct CopiedFlash {
    target: Copied,
    path: PathBuf,
}

#[derive(Clone)]
pub(crate) struct NoteCollapse {
    path: PathBuf,
    index: usize,
    live: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum PresetError {
    Name,
    Instructions,
    Duplicate,
}

impl PresetError {
    pub(crate) fn message(self) -> String {
        match self {
            Self::Name => tr!("Give the preset a name."),
            Self::Instructions => tr!("Describe how the summary should be written."),
            Self::Duplicate => tr!("A preset with that name already exists."),
        }
    }
}

pub(crate) struct PresetDraft {
    index: Option<usize>,
    name: Entity<InputState>,
    instructions: Entity<TextareaState>,
    error: Option<PresetError>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PrepPhase {
    CheckingPermissions,
}

impl PrepPhase {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::CheckingPermissions => "Checking permissions and input…",
        }
    }
}

pub(crate) enum Prep {
    Phase(PrepPhase),
    Done(Result<preflight::Report, String>),
}

pub(crate) struct Tenca {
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
    toast_closing: HashSet<String>,
    toast_scheduled: HashSet<String>,
    meters: Option<Entity<AudioMeters>>,
    mic_silent: bool,
    transcript: Entity<LiveTranscript>,
    notes_view: Entity<LiveNotesCache>,
    sidebar_view: Entity<SidebarCache>,
    handle: Option<Handle>,
    finishing: Option<Finishing>,
    session: Option<Session>,
    sessions: Vec<session::Entry>,
    search_query: String,
    search_results: Vec<session::Entry>,
    meetings_filter: MeetingsFilter,
    meetings_sort: MeetingsSort,
    meetings_page: usize,
    viewing: Option<Open>,
    route: Route,
    live: bool,
    started: Option<Instant>,
    tab: Tab,
    settings_section: SettingsSection,
    renaming: bool,
    note_input: Entity<TextareaState>,
    note_focus_pending: bool,
    notes: Vec<Note>,
    transcript_scroll: ScrollHandle,
    editing_note: Option<usize>,
    editing_note_live: bool,
    note_edit: Option<Entity<TextareaState>>,
    note_edit_subscription: Option<Subscription>,
    summary_endpoint: Entity<InputState>,
    summary_model: Entity<InputState>,
    summary_model_list: Entity<ListState<SummaryModelList>>,
    summary_models_generation: u64,
    summary_models_key: Option<(String, String)>,
    summary_models_loading: bool,
    summary_models_loaded: bool,
    summary_key: Entity<InputState>,
    summary_target: Option<PathBuf>,
    summary_error: Option<(PathBuf, String)>,
    summary_preset_draft: Option<PresetDraft>,
    chat_input: Entity<TextareaState>,
    chat_history_scroll: ScrollHandle,
    chats: HashMap<PathBuf, chat_core::ChatThread>,
    chat_open: bool,
    chat_history_open: bool,
    chat_anim_seq: u64,
    chat_pending: Option<ChatPending>,
    chat_error: Option<ChatFailure>,
    chat_load_errors: HashMap<PathBuf, String>,
    chat_clear_confirm: bool,
    live_chat: chat_core::ChatThread,
    live_chat_input: Entity<TextareaState>,
    live_chat_scroll: ScrollHandle,
    live_chat_pending: Option<LiveChatPending>,
    live_chat_error: Option<LiveChatFailure>,
    live_chat_clear_pending: bool,
    live_chat_request_seq: u64,
    focus_handle: FocusHandle,
    speaker: SpeakerFilter,
    confirm_delete: bool,
    live_scroll: ScrollHandle,
    live_page_scroll: ScrollHandle,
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
    copied: Option<CopiedFlash>,
    copied_seq: u64,
    note_collapse: Option<NoteCollapse>,
    note_collapse_at: Option<Instant>,
    note_enter: Option<(usize, Instant)>,
    live_ticker_windows: Vec<u64>,
    live_tick_last: Option<Instant>,
    live_notes_motion: bool,
    pulse_seen: HashMap<&'static str, (usize, Option<Instant>)>,
    follow_playback: bool,
    audio_bar_bounds: Rc<Cell<Bounds<Pixels>>>,
    download_rates: HashMap<String, DownloadRate>,
    main_window: AnyWindowHandle,
    main_visible: bool,
    pub(crate) main_active: bool,
    pub(crate) _visibility: Option<Subscription>,
    pub(crate) _activation: Option<Subscription>,
    control_window: Option<AnyWindowHandle>,
    control_opening: bool,
    control_pos: Option<Point<Pixels>>,
    tray: Option<tray::Tray>,
}

impl Drop for Tenca {
    fn drop(&mut self) {
        self.engine.shutdown();
    }
}

impl Tenca {
    pub(crate) fn current_meeting_path(&self) -> Option<&Path> {
        match &self.route {
            Route::Meeting(path) => Some(path.as_path()),
            _ => None,
        }
    }

    pub(crate) fn sidebar_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};

        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.config.ui.sidebar_collapsed.hash(&mut hash);
        self.config.ui.language.hash(&mut hash);
        self.search_query.hash(&mut hash);
        self.sessions.len().hash(&mut hash);
        for entry in &self.sessions {
            entry.name.hash(&mut hash);
            entry.title.hash(&mut hash);
            entry.path.hash(&mut hash);
        }
        self.search_results.len().hash(&mut hash);
        for entry in &self.search_results {
            entry.name.hash(&mut hash);
            entry.title.hash(&mut hash);
            entry.path.hash(&mut hash);
        }
        self.route.hash(&mut hash);
        self.checking.hash(&mut hash);
        self.live.hash(&mut hash);
        self.handle.is_some().hash(&mut hash);
        self.finishing.is_some().hash(&mut hash);
        self.summary_target.hash(&mut hash);
        hash.finish()
    }

    pub(crate) fn copied_active(&self, target: Copied, path: &Path) -> bool {
        self.copied
            .as_ref()
            .is_some_and(|flash| flash.target == target && flash.path == path)
    }

    pub(crate) fn count_pulse_active(&self, key: &'static str) -> bool {
        self.pulse_seen.get(key).is_some_and(|(_, started)| {
            started.is_some_and(|at| at.elapsed() < COUNT_PULSE_DURATION)
        })
    }

    pub(crate) fn count_glow(&mut self, key: &'static str, count: usize) -> f32 {
        let now = Instant::now();
        match self.pulse_seen.get(key).copied() {
            Some((previous, _)) if previous != count => {
                self.pulse_seen.insert(key, (count, Some(now)));
                1.0
            }
            Some((_, Some(started))) => {
                let elapsed = now.duration_since(started);
                if elapsed < COUNT_PULSE_DURATION {
                    1.0 - crate::app::views::widgets::ease_out_cubic(
                        elapsed.as_secs_f32() / COUNT_PULSE_DURATION.as_secs_f32(),
                    )
                } else {
                    0.0
                }
            }
            Some((_, None)) => 0.0,
            None => {
                self.pulse_seen.insert(key, (count, None));
                0.0
            }
        }
    }
}
