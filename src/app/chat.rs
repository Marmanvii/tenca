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
        ChatFailureKind::Message(message) => message.clone(),
    }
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
        });
        if self.chat_history_open {
            self.chat_history_scroll.scroll_to_bottom();
        }
        cx.notify();

        let request_path = path;
        let request_question = question;
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let task_path = request_path.clone();
                let task_question = request_question.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let meeting = meeting::read(&task_path)
                            .map_err(|err| ChatFailureKind::Message(err.to_string()))?;
                        chat_core::ask(&settings, &meeting, &history, &task_question)
                            .map_err(ChatFailureKind::Llm)
                    })
                    .await;
                this.update(&mut cx, |this, cx| {
                    let matches = this.chat_pending.as_ref().is_some_and(|pending| {
                        pending.path == request_path && pending.question == request_question
                    });
                    if !matches {
                        return;
                    }
                    this.chat_pending = None;
                    match result {
                        Ok(answer) => {
                            if !request_path.is_file() {
                                cx.notify();
                                return;
                            }
                            let save_result = {
                                let thread = this.chats.entry(request_path.clone()).or_default();
                                thread.push_pair(&request_question, &answer);
                                chat_core::store::save(&session::chat_path(&request_path), thread)
                            };
                            if let Err(err) = save_result {
                                this.notice = Some(Notice::error(err.to_string(), None));
                            } else {
                                this.chat_load_errors.remove(&request_path);
                            }
                            if this.route == Route::Meeting(request_path.clone())
                                && this.chat_history_open
                            {
                                this.chat_history_scroll.scroll_to_bottom();
                            }
                        }
                        Err(kind) => {
                            if !request_path.is_file() {
                                cx.notify();
                                return;
                            }
                            this.chat_error = Some(ChatFailure {
                                path: request_path,
                                question: request_question,
                                kind,
                            });
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}
