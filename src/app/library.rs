use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.config.ui.sidebar_collapsed = !self.config.ui.sidebar_collapsed;
        self.config.save();
        cx.notify();
    }

    pub(crate) fn apply_search(&mut self, cx: &mut Context<Self>) {
        let text = self.query.read(cx).value().trim().to_string();
        if self.search_query != text {
            self.meetings_page = 1;
        }
        self.search_query = text.clone();
        self.search_results = if text.is_empty() {
            self.sessions.clone()
        } else {
            session::search(&text)
        };
    }

    pub(crate) fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        self.sessions = session::list();
        self.apply_search(cx);
    }

    pub(crate) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.apply_search(cx);
        cx.notify();
    }

    pub(crate) fn attach_title(
        &mut self,
        path: &Path,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let path = path.to_path_buf();
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, _, event: &InputEvent, _window, cx| {
                match event {
                    InputEvent::Change => {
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
                    InputEvent::PressEnter { .. } => {
                        this.renaming = false;
                        this.refresh_sessions(cx);
                        cx.notify();
                    }
                    _ => {}
                }
            },
        );
        self.subscriptions.push(subscription);
        self.title_input = Some(input);
    }

    pub(crate) fn rename_entry(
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

    pub(crate) fn request_delete_entry(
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

    pub(crate) fn open(
        &mut self,
        entry: session::Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.finishing.is_some() {
            self.live = true;
            cx.notify();
            return;
        }
        self.stop_playback();
        self.flush_note_collapse(cx);
        let title = title_of(&entry);
        self.attach_title(&entry.path, title, window, cx);
        self.viewing = Some(Open {
            meeting: meeting::read(&entry.path).unwrap_or_default(),
        });
        self.tab = Tab::Transcript;
        self.renaming = false;
        self.clear_note_edit();
        self.transcript_scroll = ScrollHandle::new();
        self.summary_error = None;
        self.prepare_chat_for_meeting(&entry.path, window, cx);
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

    pub(crate) fn delete_meeting(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.stop_playback();
        if let Err(err) = std::fs::remove_file(path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                self.notice = Some(Notice::error_args(
                    "Couldn't delete the meeting: {reason}.",
                    &[("reason", errors::io_problem(&err).into())],
                    None,
                ));
                cx.notify();
                return;
            }
        }
        let _ = std::fs::remove_file(session::audio_path(path));
        let _ = chat_core::store::remove(&session::chat_path(path));
        self.forget_chat(path);
        self.chat_open = false;
        self.chat_history_open = false;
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
}
