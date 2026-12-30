use crate::app::prelude::*;
use crate::app::*;

impl Tenca {
    pub(crate) fn add_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        self.note_enter = Some((self.notes.len() - 1, Instant::now()));
        self.live_notes_motion = true;
        self.note_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub(crate) fn reload_meeting(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(open) = self.viewing.as_mut() {
            open.meeting = meeting::read(path).unwrap_or_default();
        }
        self.refresh_sessions(cx);
        cx.notify();
    }

    pub(crate) fn begin_note_edit(
        &mut self,
        index: usize,
        text: String,
        live: bool,
        path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(text)
                .auto_grow(1, 8)
                .submit_on_enter(true)
        });
        let focus = input.read(cx).focus_handle(cx);
        let subscription = cx.subscribe_in(&input, window, {
            let path = path.clone();
            move |this, _, event: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    let Some(index) = this.editing_note else {
                        return;
                    };
                    if live {
                        this.save_live_note(index, cx);
                    } else if let Some(path) = path.as_ref() {
                        this.save_note(path, index, cx);
                    }
                }
            }
        });
        self.note_edit_subscription = Some(subscription);
        self.note_edit = Some(input);
        self.editing_note = Some(index);
        self.editing_note_live = live;
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn clear_note_edit(&mut self) {
        self.editing_note = None;
        self.editing_note_live = false;
        self.note_edit = None;
        self.note_edit_subscription = None;
    }

    pub(crate) fn save_note(&mut self, path: &Path, index: usize, cx: &mut Context<Self>) {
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
        self.clear_note_edit();
        self.reload_meeting(path, cx);
    }

    pub(crate) fn request_delete_note(
        &mut self,
        path: &Path,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.start_note_collapse(path.to_path_buf(), index, false, cx);
    }

    pub(crate) fn request_delete_live_note(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(path) = self.session.as_ref().map(|s| s.path().to_path_buf()) else {
            return;
        };
        self.start_note_collapse(path, index, true, cx);
    }

    fn start_note_collapse(
        &mut self,
        path: PathBuf,
        index: usize,
        live: bool,
        cx: &mut Context<Self>,
    ) {
        if self.note_collapse.is_some() {
            return;
        }
        self.note_collapse = Some(NoteCollapse { path, index, live });
        self.note_collapse_at = Some(Instant::now());
        if live {
            self.live_notes_motion = true;
        }
        cx.notify();
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                let _ = this.update(&mut cx, |this, cx| {
                    this.flush_note_collapse(cx);
                });
            }
        })
        .detach();
    }

    pub(crate) fn flush_note_collapse(&mut self, cx: &mut Context<Self>) {
        let Some(collapse) = self.note_collapse.take() else {
            return;
        };
        self.note_collapse_at = None;
        if collapse.live {
            self.delete_live_note_at(&collapse.path, collapse.index, cx);
        } else {
            self.delete_note(&collapse.path, collapse.index, cx);
        }
        cx.notify();
    }

    pub(crate) fn delete_note(&mut self, path: &Path, index: usize, cx: &mut Context<Self>) {
        let removed = meeting::read(path)
            .ok()
            .and_then(|meeting| meeting.notes.get(index).cloned());
        if let Err(err) = meeting::remove_note(path, index) {
            eprintln!("note: {err:#}");
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.undo_note = removed.map(|note| UndoNote {
            id: next_toast_id(),
            path: path.to_path_buf(),
            index,
            note,
        });
        if self.current_meeting_path() == Some(path) {
            self.clear_note_edit();
            self.reload_meeting(path, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn undo_delete_note(&mut self, cx: &mut Context<Self>) {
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
        if let Some(collapse) = self.note_collapse.as_mut() {
            if !collapse.live && collapse.path == path && index <= collapse.index {
                collapse.index += 1;
            }
        }
        self.undo_note = None;
        self.reload_meeting(&path, cx);
    }

    pub(crate) fn save_live_note(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(input) = self.note_edit.as_ref() else {
            return;
        };
        let text = input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(path) = self.session.as_ref().map(|s| s.path().to_path_buf()) else {
            return;
        };
        if let Err(err) = meeting::update_note(&path, index, &text) {
            eprintln!("note: {err:#}");
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        if let Some(note) = self.notes.get_mut(index) {
            note.text = text;
        }
        self.clear_note_edit();
        cx.notify();
    }

    fn delete_live_note_at(&mut self, path: &Path, index: usize, cx: &mut Context<Self>) {
        if let Err(err) = meeting::remove_note(path, index) {
            eprintln!("note: {err:#}");
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        let is_session = self.session.as_ref().is_some_and(|s| s.path() == path);
        if is_session {
            if index < self.notes.len() {
                self.notes.remove(index);
            }
            self.note_enter = None;
            if self.editing_note_live {
                match self.editing_note {
                    Some(editing) if editing == index => self.clear_note_edit(),
                    Some(editing) if editing > index => self.editing_note = Some(editing - 1),
                    _ => {}
                }
            }
        } else if self.current_meeting_path() == Some(path) {
            self.reload_meeting(path, cx);
        }
        cx.notify();
    }

    pub(crate) fn jump_to_note_time(&mut self, at: f64, cx: &mut Context<Self>) {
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
}
