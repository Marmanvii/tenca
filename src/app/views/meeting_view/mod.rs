use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::*;

pub(crate) mod audio;
pub(crate) mod banners;
pub(crate) mod chat;
pub(crate) mod content;
pub(crate) mod header;

impl Tenca {
    pub(crate) fn meeting_view(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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
        let subtitle = when(&name);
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

        let (rows, active_child) = match self.tab {
            Tab::Transcript => self.meeting_transcript_rows(
                path,
                &name,
                &lines,
                has_audio,
                active_line,
                window,
                cx,
            ),
            Tab::Notes => (self.meeting_notes_rows(path, &notes, cx), None),
            Tab::Summary => (self.meeting_summary_rows(path, &summary, cx), None),
        };
        let tabs = self.meeting_tabs(&lines, &notes, &summary, window, cx);
        let top = self.meeting_heading(path, subtitle, cx);
        let filter_bar = match self.tab {
            Tab::Transcript => self.meeting_filter_bar(path, &lines, active_line, cx),
            Tab::Summary => self.meeting_summary_header(path, &summary, cx),
            Tab::Notes => None,
        };
        let audio_strip = if has_audio {
            self.meeting_audio_card(path, &audio_path, window, cx)
        } else {
            None
        };
        let delete_banner = self.meeting_delete_banner(path, cx);
        let audio_delete_banner = self.meeting_audio_delete_banner(path, has_audio, cx);
        let note_undo_banner = self.meeting_note_undo_banner(path, cx);
        let summary_undo_banner = self.meeting_summary_undo_banner(path, cx);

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

        let workspace = div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .overflow_hidden()
            .children(audio_strip)
            .child(tabs)
            .child(
                div()
                    .relative()
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .children(filter_bar)
                    .child(
                        div()
                            .id("meeting-body")
                            .v_flex()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .px(px(14.))
                            .pt(px(14.))
                            .pb(px(14.))
                            .overflow_y_scroll()
                            .track_scroll(&self.transcript_scroll)
                            .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| {
                                if this.follow_playback {
                                    this.follow_playback = false;
                                    cx.notify();
                                }
                            }))
                            .children(rows),
                    )
                    .vertical_scrollbar(&self.transcript_scroll),
            )
            .child(self.meeting_chat(path, window, cx));

        div()
            .h_flex()
            .items_stretch()
            .justify_center()
            .size_full()
            .min_h_0()
            .min_w_0()
            .pt(px(30.))
            .pb(px(22.))
            .child(
                div()
                    .v_flex()
                    .gap_5()
                    .w_full()
                    .max_w(px(840.))
                    .min_h_0()
                    .px(px(38.))
                    .children(self.recording_banner(cx))
                    .children(self.notice_view(cx))
                    .child(top)
                    .children(delete_banner)
                    .children(audio_delete_banner)
                    .children(note_undo_banner)
                    .children(summary_undo_banner)
                    .child(workspace),
            )
    }
}
