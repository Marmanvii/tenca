use crate::app::prelude::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn stop_playback(&mut self) {
        self.playback = None;
        self.confirm_audio_delete = false;
    }

    pub(crate) fn toggle_audio(&mut self, meeting: &Path, cx: &mut Context<Self>) {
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

    pub(crate) fn seek_audio(&mut self, meeting: &Path, fraction: f32, cx: &mut Context<Self>) {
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

    pub(crate) fn seek_to_time(&mut self, meeting: &Path, at: f64, cx: &mut Context<Self>) {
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
        if let Some(player) = self.playback.as_ref() {
            if player.path() == &audio_path && !player.finished() && player.is_paused() {
                player.toggle_pause();
                self.follow_playback = true;
                cx.notify();
            }
        }
    }

    pub(crate) fn follow_current_line(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn start_playback(&mut self, meeting: &Path, fraction: f32, cx: &mut Context<Self>) {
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

    pub(crate) fn delete_audio(&mut self, meeting: &Path, cx: &mut Context<Self>) {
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
                self.notice = Some(Notice::success_key("Deleted meeting audio."));
                self.refresh_sessions(cx);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                self.confirm_audio_delete = false;
                self.refresh_sessions(cx);
            }
            Err(err) => {
                self.confirm_audio_delete = false;
                self.notice = Some(Notice::error_args(
                    "Couldn't delete the recording: {reason}.",
                    &[("reason", errors::io_problem(&err).into())],
                    None,
                ));
            }
        }
        cx.notify();
    }
}
