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
        self.editing_note = None;
        self.note_edit = None;
        self.reload_meeting(path, cx);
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
        self.editing_note = None;
        self.note_edit = None;
        self.undo_note = removed.map(|note| UndoNote {
            path: path.to_path_buf(),
            index,
            note,
        });
        self.reload_meeting(path, cx);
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
        self.undo_note = None;
        self.reload_meeting(&path, cx);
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
