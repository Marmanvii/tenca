use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;
use gpui::Animation;

fn rec_dot(cx: &mut Context<Tenca>) -> impl IntoElement {
    let dot = div()
        .size(px(10.))
        .rounded_full()
        .flex_shrink_0()
        .bg(cx.theme().danger);
    dot.with_animation(
        "live-rec-dot",
        Animation::new(Duration::from_millis(1400)).repeat(),
        |dot, delta| {
            let wave = 1.0 - (2.0 * delta - 1.0).abs();
            dot.opacity(1.0 - 0.65 * wave)
        },
    )
}

impl Tenca {
    pub(crate) fn live_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if self.note_focus_pending {
            self.note_focus_pending = false;
            let focus = self.note_input.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
            });
        }
        let elapsed = self.started.map(|at| at.elapsed().as_secs_f64()).unwrap_or(0.0);
        let elapsed_text = clock(elapsed);
        let session_title = self
            .session
            .as_ref()
            .map(|session| session.display_title())
            .unwrap_or_else(|| "Meeting".to_string());
        let file = self
            .session
            .as_ref()
            .map(|session| session.file_name())
            .unwrap_or_default();
        let subtitle = if file.is_empty() {
            format!("{session_title} · saving to Documents/Tenca")
        } else {
            format!("{session_title} · saving to Documents/Tenca · {file}")
        };
        let meters = self.meters.clone();
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;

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
                    .text_color(muted),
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
                Label::new("Notes are timestamped to the moment you add them.")
                    .text_sm()
                    .text_color(muted),
            );
        }
        for (index, note) in self.notes.iter().enumerate() {
            if self.editing_note == Some(index) && self.editing_note_live {
                if let Some(input) = self.note_edit.as_ref() {
                    note_rows = note_rows.child(live_note_edit_row(index, note.at, input, cx));
                    continue;
                }
            }
            note_rows = note_rows.child(live_note_row(
                format!("live-note-{index}"),
                index,
                note,
                cx,
            ));
        }

        let stop_shortcut = if platform::MACOS { "⌘." } else { "Ctrl ." };
        let stop_tip = if self.config.transcription_mode == TranscriptionMode::Batch {
            format!("Stop recording and transcribe ({stop_shortcut})")
        } else {
            format!("Stop recording ({stop_shortcut})")
        };
        let stop = Button::new("stop")
            .danger()
            .icon(IconName::Square)
            .label("Stop")
            .tooltip(stop_tip)
            .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx)));

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(page_heading(IconName::Mic, "Recording", subtitle, stop, cx))
            .child(divider(cx));

        let status = div()
            .h_flex()
            .items_center()
            .gap_5()
            .w_full()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .child(rec_dot(cx))
                    .child(
                        div()
                            .id("live-recording-time")
                            .role(gpui::Role::Label)
                            .aria_label("Recording time")
                            .aria_value(elapsed_text.clone())
                            .child(
                                Label::new(elapsed_text)
                                    .text_3xl()
                                    .line_height(rems(2.5))
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .font_weight(FontWeight::MEDIUM),
                            ),
                    ),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(32.))
                    .flex_shrink_0()
                    .bg(border),
            )
            .children(meters);

        let silence_hint = self.mic_silent.then(|| {
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().danger.opacity(0.28))
                .bg(cx.theme().danger.opacity(0.06))
                .px_3()
                .py_2()
                .child(Icon::new(IconName::CircleAlert).text_color(cx.theme().danger))
                .child(
                    Label::new("No microphone signal — check the input device or permissions.")
                        .text_sm(),
                )
                .child(div().flex_1())
                .child(if let Some(url) = preflight::MIC_SETTINGS {
                    Button::new("mic-settings")
                        .outline()
                        .compact()
                        .label("Open Settings")
                        .on_click(move |_, _, _| platform::open(url))
                        .into_any_element()
                } else {
                    Button::new("mic-settings")
                        .outline()
                        .compact()
                        .label("Open Settings")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stop_playback();
                            this.route = Route::Settings;
                            this.settings_section = SettingsSection::Transcription;
                            this.live = false;
                            cx.notify();
                        }))
                        .into_any_element()
                })
        });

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
                        div()
                            .v_flex()
                            .gap_2()
                            .w_full()
                            .child(
                                Textarea::new(&self.note_input)
                                    .aria_label("Add a note")
                                    .w_full(),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .w_full()
                                    .child(
                                        Label::new("Enter saves · Shift+Enter adds a line")
                                            .text_xs()
                                            .text_color(muted)
                                            .flex_1(),
                                    )
                                    .child(
                                        Button::new("add-note")
                                            .outline()
                                            .compact()
                                            .label("Add note")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.add_note(window, cx)
                                            })),
                                    ),
                            ),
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
                .child(status)
                .children(silence_hint)
                .child(panes),
        )
    }
}
