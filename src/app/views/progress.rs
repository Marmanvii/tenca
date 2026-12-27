use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn preparing_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let checking = self.checking;
        let title = if checking {
            tr!("Starting meeting")
        } else {
            tr!("Meeting did not start")
        };
        let subtitle = if checking {
            tr!("Setting up the engine, permissions and input.")
        } else {
            tr!("The meeting is not recording.")
        };
        let action: AnyElement = if checking {
            div().into_any_element()
        } else {
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(
                    ghost_button("prep-back")
                        .icon(IconName::X)
                        .label(tr!("Back"))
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
                        .label(tr!("Try again"))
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
                                    Label::new(tr!("Getting ready to record"))
                                        .text_base()
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    Label::new(tr!("Tenca is preparing the local engine and input devices. On a first run this can take a few minutes while the environment installs."))
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        ),
                )
                .children(
                    (self.notice.as_ref().and_then(|notice| notice.progress).is_none())
                        .then(|| progress_bar("preparing-progress", tr!("Preparing meeting"), 0.0, true, cx)),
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
                                Label::new(tr!("If macOS asks for Microphone or System Audio access, choose Allow. Recording starts automatically when setup finishes."))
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

    pub(crate) fn finishing_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let cancel = Button::new("cancel-finishing")
            .outline()
            .icon(IconName::X)
            .label(tr!("Cancel"))
            .on_click(cx.listener(|this, _, _, cx| this.cancel_finishing(cx)));
        let batch = self.config.transcription_mode == TranscriptionMode::Batch;
        let lines = self.transcript.read(cx).lines().to_vec();
        let mut transcript_rows = div().v_flex().gap_0();
        if lines.is_empty() {
            transcript_rows = transcript_rows.child(
                Label::new(if batch {
                    tr!("Transcribing both channels. The transcript appears when the full recording is ready.")
                } else {
                    tr!("Waiting for the last utterances to finish transcribing.")
                })
                .text_sm()
                .text_color(cx.theme().muted_foreground),
            );
        }
        for (index, line) in lines.iter().enumerate() {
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
                                    tr!("Transcribing the meeting")
                                } else {
                                    tr!("Transcription in progress")
                                })
                                    .text_base()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new(if batch {
                                    tr!("The recording is saved. Tenca is transcribing both channels of the full meeting; the transcript appears when it finishes.")
                                } else {
                                    tr!("The recording is saved. Tenca is transcribing the remaining audio and writes each line as it finishes. You can cancel and keep the transcript so far.")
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
                    tr!("Batch transcription")
                } else {
                    tr!("Finishing transcription")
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
                        tr!("Transcribing meeting")
                    } else {
                        tr!("Finishing transcription")
                    },
                    if batch {
                        tr!("The recording is saved. Preparing the full transcript now.")
                    } else {
                        tr!("The recording stopped while audio was still being transcribed.")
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
                        .child(section_label(tr!("Transcript")))
                        .child(
                            card(cx)
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .p_4()
                                .child(
                                    div()
                                        .relative()
                                        .flex_1()
                                        .min_h_0()
                                        .w_full()
                                        .child(
                                            div()
                                                .id("finishing-transcript")
                                                .size_full()
                                                .overflow_y_scroll()
                                                .track_scroll(&self.live_scroll)
                                                .child(transcript_rows),
                                        )
                                        .vertical_scrollbar(&self.live_scroll),
                                ),
                        ),
                ),
        )
    }
}
