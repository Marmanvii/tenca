use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;

impl Tenca {
    pub(crate) fn live_view(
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
}
