use crate::app::prelude::*;
use crate::app::*;
use tenca::tr;

pub(crate) fn chat_error_text(kind: &ChatFailureKind) -> String {
    match kind {
        ChatFailureKind::Llm(llm::LlmError::Transport) => tr!(
            "The chat endpoint didn't answer. Check the endpoint URL and your internet connection."
        ),
        ChatFailureKind::Llm(llm::LlmError::Http { status, detail }) => {
            errors::http_status_message(&tr!("The chat endpoint"), *status, detail)
        }
        ChatFailureKind::Llm(llm::LlmError::InvalidJson) => {
            tr!("The chat endpoint returned a response Tenca couldn't read.")
        }
        ChatFailureKind::Llm(llm::LlmError::MissingContent) => {
            tr!("The chat endpoint returned a response without an answer. Check the model in Settings.")
        }
        ChatFailureKind::Llm(llm::LlmError::EmptyContent) => {
            tr!("The chat endpoint returned an empty answer. Try again.")
        }
        ChatFailureKind::Llm(llm::LlmError::Incomplete) => {
            tr!("The chat response stopped unexpectedly. Try again.")
        }
        ChatFailureKind::Llm(llm::LlmError::Provider { detail }) => {
            tr!("The chat endpoint returned an error: {detail}", detail = detail)
        }
        ChatFailureKind::Message(message) => message.clone(),
    }
}

enum ChatStreamEvent {
    Delta(String),
    Done(Result<String, ChatFailureKind>),
}

impl Tenca {
    pub(crate) fn load_chat_for(&mut self, path: &Path) {
        if self.chats.contains_key(path) {
            return;
        }
        let chat_file = session::chat_path(path);
        match chat_core::store::load(&chat_file) {
            Ok(thread) => {
                self.chats.insert(path.to_path_buf(), thread);
            }
            Err(err) => {
                let message = err.to_string();
                self.chats
                    .insert(path.to_path_buf(), chat_core::ChatThread::default());
                self.chat_load_errors
                    .insert(path.to_path_buf(), message.clone());
                self.notice = Some(Notice::error(message, None));
            }
        }
    }

    pub(crate) fn prepare_chat_for_meeting(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_chat_for(path);
        self.chat_open = false;
        self.chat_history_open = false;
        self.chat_clear_confirm = false;
        self.chat_error = None;
        self.chat_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    pub(crate) fn reset_chat_panel(&mut self, path: &Path) {
        self.load_chat_for(path);
        self.chat_open = false;
        self.chat_history_open = false;
        self.chat_clear_confirm = false;
        self.chat_error = None;
    }

    pub(crate) fn forget_chat(&mut self, path: &Path) {
        self.chats.remove(path);
        self.chat_load_errors.remove(path);
        if self
            .chat_pending
            .as_ref()
            .is_some_and(|pending| pending.path == path)
        {
            self.chat_pending = None;
        }
        if self
            .chat_error
            .as_ref()
            .is_some_and(|failure| failure.path == path)
        {
            self.chat_error = None;
        }
        self.chat_clear_confirm = false;
    }

    pub(crate) fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_open = true;
        self.chat_history_open = false;
        self.chat_clear_confirm = false;
        self.chat_anim_seq = self.chat_anim_seq.wrapping_add(1);
        let focus = self.chat_input.read(cx).focus_handle(cx);
        window.defer(cx, move |window, cx| {
            window.focus(&focus, cx);
        });
        cx.notify();
    }

    pub(crate) fn minimize_chat(&mut self, cx: &mut Context<Self>) {
        self.chat_open = false;
        self.chat_history_open = false;
        self.chat_clear_confirm = false;
        cx.notify();
    }

    pub(crate) fn toggle_chat_history(&mut self, cx: &mut Context<Self>) {
        self.chat_history_open = !self.chat_history_open;
        self.chat_clear_confirm = false;
        self.chat_anim_seq = self.chat_anim_seq.wrapping_add(1);
        if self.chat_history_open {
            self.chat_history_scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    pub(crate) fn close_chat_history(&mut self, cx: &mut Context<Self>) {
        self.chat_history_open = false;
        self.chat_clear_confirm = false;
        cx.notify();
    }

    pub(crate) fn request_clear_chat(&mut self, cx: &mut Context<Self>) {
        if self.chat_pending.is_some() {
            return;
        }
        self.chat_clear_confirm = true;
        cx.notify();
    }

    pub(crate) fn cancel_clear_chat(&mut self, cx: &mut Context<Self>) {
        self.chat_clear_confirm = false;
        cx.notify();
    }

    pub(crate) fn clear_chat(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = chat_core::store::remove(&session::chat_path(path)) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.chats.remove(path);
        self.chat_load_errors.remove(path);
        if self
            .chat_pending
            .as_ref()
            .is_some_and(|pending| pending.path == path)
        {
            self.chat_pending = None;
        }
        if self
            .chat_error
            .as_ref()
            .is_some_and(|failure| failure.path == path)
        {
            self.chat_error = None;
        }
        self.chat_clear_confirm = false;
        self.chat_history_open = false;
        if self.current_meeting_path() == Some(path) {
            self.chat_input
                .update(cx, |state, cx| state.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(crate) fn send_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.chat_pending.is_some() {
            return;
        }
        let Some(path) = self.current_meeting_path().map(|path| path.to_path_buf()) else {
            return;
        };
        if self.chat_load_errors.contains_key(&path) {
            return;
        }
        if !summarize::configured(&self.config.summary) {
            return;
        }
        let question = self.chat_input.read(cx).value().trim().to_string();
        if question.is_empty() {
            return;
        }
        if !self
            .viewing
            .as_ref()
            .is_some_and(|open| chat_core::has_context(&open.meeting))
        {
            return;
        }
        self.chat_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.begin_chat_request(path, question, cx);
    }

    pub(crate) fn retry_chat(&mut self, cx: &mut Context<Self>) {
        if self.chat_pending.is_some() {
            return;
        }
        let Some(failure) = self.chat_error.take() else {
            return;
        };
        if !failure.path.is_file() {
            return;
        }
        self.begin_chat_request(failure.path, failure.question, cx);
    }

    fn begin_chat_request(&mut self, path: PathBuf, question: String, cx: &mut Context<Self>) {
        let history = self
            .chats
            .get(&path)
            .map(|thread| thread.trimmed_history().to_vec())
            .unwrap_or_default();
        let settings = self.config.summary.clone();
        self.chat_error = None;
        self.chat_clear_confirm = false;
        self.chat_open = true;
        self.chat_pending = Some(ChatPending {
            path: path.clone(),
            question: question.clone(),
            answer: String::new(),
        });
        if self.chat_history_open {
            self.chat_history_scroll.scroll_to_bottom();
        }
        cx.notify();

        let request_path = path;
        let request_question = question;
        let thread_path = request_path.clone();
        let thread_question = request_question.clone();
        let (tx, rx) = std::sync::mpsc::channel::<ChatStreamEvent>();
        std::thread::spawn(move || {
            let result = (|| -> Result<String, ChatFailureKind> {
                let meeting = meeting::read(&thread_path)
                    .map_err(|err| ChatFailureKind::Message(err.to_string()))?;
                let delta_tx = tx.clone();
                chat_core::ask_stream(
                    &settings,
                    &meeting,
                    &history,
                    &thread_question,
                    move |delta| {
                        let _ = delta_tx.send(ChatStreamEvent::Delta(delta.to_string()));
                    },
                )
                .map_err(ChatFailureKind::Llm)
            })();
            let _ = tx.send(ChatStreamEvent::Done(result));
        });
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    let mut chunk = String::new();
                    let mut done: Option<Result<String, ChatFailureKind>> = None;
                    loop {
                        match rx.try_recv() {
                            Ok(ChatStreamEvent::Delta(delta)) => chunk.push_str(&delta),
                            Ok(ChatStreamEvent::Done(result)) => {
                                done = Some(result);
                                break;
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                done = Some(Err(ChatFailureKind::Message(tr!(
                                    "The chat response stopped unexpectedly. Try again."
                                ))));
                                break;
                            }
                        }
                    }
                    let finished = done.is_some();
                    if !chunk.is_empty() || finished {
                        let update_path = request_path.clone();
                        let update_question = request_question.clone();
                        let update_chunk = chunk;
                        let update_done = done;
                        this.update(&mut cx, |this, cx| {
                            let matches = this.chat_pending.as_ref().is_some_and(|pending| {
                                pending.path == update_path && pending.question == update_question
                            });
                            if !matches {
                                return;
                            }
                            if !update_chunk.is_empty() {
                                if let Some(pending) = this.chat_pending.as_mut() {
                                    pending.answer.push_str(&update_chunk);
                                }
                                if this.chat_history_open {
                                    this.chat_history_scroll.scroll_to_bottom();
                                }
                            }
                            if let Some(result) = update_done {
                                this.chat_pending = None;
                                this.finish_chat_request(
                                    update_path,
                                    update_question,
                                    result,
                                    cx,
                                );
                            }
                            cx.notify();
                        })
                        .ok();
                    }
                    if finished {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(30))
                        .await;
                }
            }
        })
        .detach();
    }

    fn finish_chat_request(
        &mut self,
        path: PathBuf,
        question: String,
        result: Result<String, ChatFailureKind>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(answer) => {
                if !path.is_file() {
                    return;
                }
                let save_result = {
                    let thread = self.chats.entry(path.clone()).or_default();
                    thread.push_pair(&question, &answer);
                    chat_core::store::save(&session::chat_path(&path), thread)
                };
                if let Err(err) = save_result {
                    self.notice = Some(Notice::error(err.to_string(), None));
                } else {
                    self.chat_load_errors.remove(&path);
                }
                if self.route == Route::Meeting(path.clone()) && self.chat_history_open {
                    self.chat_history_scroll.scroll_to_bottom();
                }
            }
            Err(kind) => {
                if !path.is_file() {
                    return;
                }
                self.chat_error = Some(ChatFailure {
                    path,
                    question,
                    kind,
                });
            }
        }
        cx.notify();
    }
}

impl Tenca {
    fn live_chat_meeting(&self, cx: &mut Context<Self>) -> Meeting {
        let lines = self
            .transcript
            .read(cx)
            .lines()
            .iter()
            .map(|line| meeting::Line {
                at: line.at,
                channel: line.channel,
                speaker: line.speaker,
                text: line.text.clone(),
            })
            .collect();
        let title = self
            .session
            .as_ref()
            .map(|session| session.display_title())
            .unwrap_or_default();
        Meeting {
            title,
            lines,
            notes: self.notes.clone(),
            ..Default::default()
        }
    }

    pub(crate) fn reset_live_chat(&mut self) {
        self.live_chat.clear();
        self.live_chat_pending = None;
        self.live_chat_error = None;
        self.live_chat_clear_pending = true;
    }

    pub(crate) fn send_live_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_chat_pending.is_some()
            || self.config.transcription_mode != TranscriptionMode::Streaming
            || !summarize::configured(&self.config.summary)
            || self.session.is_none()
        {
            return;
        }
        let question = self.live_chat_input.read(cx).value().trim().to_string();
        if question.is_empty() {
            return;
        }
        let meeting = self.live_chat_meeting(cx);
        if meeting.lines.is_empty() {
            return;
        }
        self.live_chat_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.begin_live_chat_request(meeting, question, cx);
    }

    fn begin_live_chat_request(
        &mut self,
        meeting: Meeting,
        question: String,
        cx: &mut Context<Self>,
    ) {
        let history = self.live_chat.trimmed_history().to_vec();
        let settings = self.config.summary.clone();
        self.live_chat_error = None;
        self.live_chat_request_seq = self.live_chat_request_seq.wrapping_add(1);
        let request_id = self.live_chat_request_seq;
        self.live_chat_pending = Some(LiveChatPending {
            id: request_id,
            question: question.clone(),
            answer: String::new(),
        });
        self.live_chat_scroll.scroll_to_bottom();
        cx.notify();

        let request_question = question;
        let thread_question = request_question.clone();
        let (tx, rx) = std::sync::mpsc::channel::<ChatStreamEvent>();
        std::thread::spawn(move || {
            let delta_tx = tx.clone();
            let result = chat_core::ask_stream(
                &settings,
                &meeting,
                &history,
                &thread_question,
                move |delta| {
                    let _ = delta_tx.send(ChatStreamEvent::Delta(delta.to_string()));
                },
            )
            .map_err(ChatFailureKind::Llm);
            let _ = tx.send(ChatStreamEvent::Done(result));
        });
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    let mut chunk = String::new();
                    let mut done: Option<Result<String, ChatFailureKind>> = None;
                    loop {
                        match rx.try_recv() {
                            Ok(ChatStreamEvent::Delta(delta)) => chunk.push_str(&delta),
                            Ok(ChatStreamEvent::Done(result)) => {
                                done = Some(result);
                                break;
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                done = Some(Err(ChatFailureKind::Message(tr!(
                                    "The chat response stopped unexpectedly. Try again."
                                ))));
                                break;
                            }
                        }
                    }
                    let finished = done.is_some();
                    if !chunk.is_empty() || finished {
                        let update_question = request_question.clone();
                        let update_chunk = chunk;
                        let update_done = done;
                        this.update(&mut cx, |this, cx| {
                            let matches = this
                                .live_chat_pending
                                .as_ref()
                                .is_some_and(|pending| pending.id == request_id);
                            if !matches {
                                return;
                            }
                            if !update_chunk.is_empty() {
                                if let Some(pending) = this.live_chat_pending.as_mut() {
                                    pending.answer.push_str(&update_chunk);
                                }
                                this.live_chat_scroll.scroll_to_bottom();
                            }
                            if let Some(result) = update_done {
                                this.live_chat_pending = None;
                                this.finish_live_chat_request(update_question, result, cx);
                            }
                            cx.notify();
                        })
                        .ok();
                    }
                    if finished {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(30))
                        .await;
                }
            }
        })
        .detach();
    }

    fn finish_live_chat_request(
        &mut self,
        question: String,
        result: Result<String, ChatFailureKind>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(answer) => {
                self.live_chat.push_pair(&question, &answer);
                self.live_chat_scroll.scroll_to_bottom();
            }
            Err(kind) => {
                self.live_chat_error = Some(LiveChatFailure { question, kind });
            }
        }
        cx.notify();
    }

    pub(crate) fn retry_live_chat(&mut self, cx: &mut Context<Self>) {
        if self.live_chat_pending.is_some()
            || self.config.transcription_mode != TranscriptionMode::Streaming
            || !summarize::configured(&self.config.summary)
            || self.session.is_none()
        {
            return;
        }
        let Some(failure) = self.live_chat_error.take() else {
            return;
        };
        let meeting = self.live_chat_meeting(cx);
        if meeting.lines.is_empty() {
            self.live_chat_error = Some(failure);
            return;
        }
        self.begin_live_chat_request(meeting, failure.question, cx);
    }

    pub(crate) fn live_seek_to_time(&mut self, at: f64, cx: &mut Context<Self>) {
        self.transcript.update(cx, |transcript, cx| {
            transcript.scroll_to_time(at, cx);
        });
        cx.notify();
    }
}
