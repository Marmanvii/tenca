use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;
use gpui::Animation;

const LISTENING_DOTS: [&str; 3] = [
    "live-listening-dot-0",
    "live-listening-dot-1",
    "live-listening-dot-2",
];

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

fn listening_dots(cx: &mut Context<Tenca>) -> Div {
    let color = cx.theme().primary;
    let count = LISTENING_DOTS.len() as f32;
    let mut row = div()
        .h_flex()
        .items_center()
        .gap(px(3.))
        .flex_shrink_0();
    for (index, id) in LISTENING_DOTS.iter().enumerate() {
        let dot = div().size(px(4.)).rounded_full().bg(color);
        let shift = index as f32 / count;
        row = row.child(dot.with_animation(
            *id,
            Animation::new(Duration::from_millis(900)).repeat(),
            move |dot, delta| {
                let phase = (delta + shift) % 1.0;
                let wave = (phase * std::f32::consts::PI).sin();
                dot.opacity(0.25 + 0.75 * wave)
            },
        ));
    }
    row
}

fn section_heading(
    title: &'static str,
    detail: String,
    animate: bool,
    cx: &mut Context<Tenca>,
) -> Div {
    let text = format!("({detail})");
    let badge: AnyElement = if animate {
        count_pulse(format!("live-count-{title}-{detail}"), text, cx).into_any_element()
    } else {
        count_label(text, cx).into_any_element()
    };
    div()
        .h_flex()
        .items_center()
        .gap_2()
        .child(section_label(title))
        .child(badge)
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
        let subtitle = format!("{session_title}, saving to Documents/Tenca");
        let meters = self.meters.clone();
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let sample_surface = cx.theme().popover;
        let status_surface = cx.theme().muted;

        let sidebar_width = if self.config.ui.sidebar_collapsed {
            64.
        } else {
            272.
        };
        let content_width = ((window.viewport_size().width - px(sidebar_width)).max(px(0.)))
            .min(px(960.))
            - px(72.);
        let stack_notes = content_width < px(760.);
        let viewport_height = window.viewport_size().height.as_f32();
        let transcript_height_px = (viewport_height * 0.4).clamp(220.0, 320.0);
        let notes_height_px = (viewport_height * 0.34).clamp(200.0, 280.0);

        let mut transcript_rows = div().v_flex().gap_0();
        if self.lines.is_empty() {
            let waiting = match self.config.transcription_mode {
                TranscriptionMode::Streaming => {
                    "Listening for speech…"
                }
                TranscriptionMode::Batch => {
                    "Recording. Transcript appears when you stop."
                }
            };
            transcript_rows = transcript_rows.child(
                div()
                    .h_flex()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .child(div().pt(px(6.)).child(listening_dots(cx)))
                    .child(
                        Label::new(waiting)
                            .text_sm()
                            .text_color(muted)
                            .flex_1(),
                    ),
            );
        }
        for (index, line) in self.lines.iter().enumerate() {
            let row = div().w_full().child(line_row(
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
            transcript_rows = transcript_rows.child(row.with_animation(
                format!("live-line-enter-{index}"),
                Animation::new(Duration::from_millis(240)).with_easing(ease_out_cubic),
                |row, delta| row.opacity(delta),
            ));
        }

        let collapsing_note = self
            .note_collapse
            .as_ref()
            .filter(|collapse| collapse.live)
            .map(|collapse| collapse.index);
        let mut note_rows = div().v_flex().gap_1();
        if self.notes.is_empty() {
            note_rows = note_rows.child(
                Label::new("No notes yet")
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
            let row = div().w_full().child(live_note_row(
                format!("live-note-{index}"),
                index,
                note,
                cx,
            ));
            if collapsing_note == Some(index) {
                note_rows = note_rows.child(row.with_animation(
                    format!("live-note-collapse-{index}"),
                    Animation::new(Duration::from_millis(160)).with_easing(ease_out_cubic),
                    |row, delta| row.opacity(1.0 - delta),
                ));
            } else {
                note_rows = note_rows.child(row.with_animation(
                    format!("live-note-enter-{index}"),
                    Animation::new(Duration::from_millis(240)).with_easing(ease_out_cubic),
                    |row, delta| row.opacity(delta),
                ));
            }
        }

        let stop_shortcut = if platform::MACOS { "⌘." } else { "Ctrl ." };
        let stop_tip = if self.config.transcription_mode == TranscriptionMode::Batch {
            format!("Stop recording and transcribe ({stop_shortcut})")
        } else {
            format!("Stop recording ({stop_shortcut})")
        };
        let stop = Button::new("stop")
            .accessibility_id("stop-recording")
            .danger()
            .icon(IconName::Square)
            .label("Stop")
            .tooltip(stop_tip)
            .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx)));

        let top = div()
            .v_flex()
            .gap_4()
            .w_full()
            .flex_shrink_0()
            .child(page_heading(IconName::Mic, "Recording", subtitle, stop, cx))
            .child(divider(cx));

        let status = div()
            .h_flex()
            .items_center()
            .gap_5()
            .w_full()
            .flex_shrink_0()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(status_surface)
            .px_4()
            .py_3()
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
                    .h(px(40.))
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
                .flex_shrink_0()
                .rounded(concentric(6., 12.))
                .border_1()
                .border_color(cx.theme().danger.opacity(0.28))
                .bg(cx.theme().danger.opacity(0.06))
                .px_3()
                .py_2()
                .child(Icon::new(IconName::CircleAlert).text_color(cx.theme().danger))
                .child(
                    Label::new("No microphone signal. Check the input device or permissions.")
                        .text_sm()
                        .flex_1(),
                )
                .child(if let Some(url) = preflight::MIC_SETTINGS {
                    Button::new("mic-settings")
                        .accessibility_id("microphone-settings")
                        .outline()
                        .compact()
                        .label("Open Settings")
                        .on_click(move |_, _, _| platform::open(url))
                        .into_any_element()
                } else {
                    Button::new("mic-settings")
                        .accessibility_id("microphone-settings")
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
        let line_count = self.lines.len();
        let lines_changed = self.count_changed("live-lines", line_count);
        let notes_changed = self.count_changed("live-notes", self.notes.len());
        let line_detail = format!(
            "{line_count} {}",
            if line_count == 1 { "line" } else { "lines" }
        );
        let batch_badge = (self.config.transcription_mode == TranscriptionMode::Batch).then(|| {
            div()
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(cx.theme().muted)
                .px_2()
                .py(px(1.))
                .child(
                    Label::new("Transcript after stop")
                        .text_xs()
                        .text_color(muted),
                )
        });
        let transcript_header = div()
            .h_flex()
            .items_center()
            .gap_3()
            .w_full()
            .child(section_heading("Transcript", line_detail, lines_changed, cx))
            .children(batch_badge)
            .child(div().flex_1())
            .children((!at_bottom && !self.lines.is_empty()).then(|| {
                Button::new("jump-latest")
                    .accessibility_id("jump-to-latest")
                    .ghost()
                    .compact()
                    .label("Jump to latest")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.live_scroll.scroll_to_bottom();
                        cx.notify();
                    }))
            }));

        let transcript_card = div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(sample_surface)
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(
                        div()
                            .id("live-transcript")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.live_scroll)
                            .px_4()
                            .py_3()
                            .child(transcript_rows),
                    )
                    .vertical_scrollbar(&self.live_scroll),
            );

        let mut notes_card = div()
            .v_flex()
            .min_h_0()
            .w_full()
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(sample_surface)
            .overflow_hidden()
            .child(
                div()
                    .id("live-notes")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .px_4()
                    .py_3()
                    .child(note_rows),
            );
        if stack_notes {
            notes_card = notes_card
                .h(px(notes_height_px))
                .flex_shrink_0();
        } else {
            notes_card = notes_card.flex_1();
        }

        let mut transcript_pane = div()
            .v_flex()
            .gap_3()
            .min_w_0()
            .min_h_0()
            .child(transcript_header)
            .child(transcript_card);
        if stack_notes {
            transcript_pane = transcript_pane
                .w_full()
                .h(px(transcript_height_px))
                .flex_shrink_0();
        } else {
            transcript_pane = transcript_pane.flex_1().h_full();
        }

        let add_note = Button::new("add-note")
            .accessibility_id("add-live-note")
            .outline()
            .compact()
            .label("Add note")
            .tooltip("Enter saves, Shift+Enter adds a line")
            .on_click(cx.listener(|this, _, window, cx| this.add_note(window, cx)));
        let mut notes_pane = div()
            .v_flex()
            .gap_3()
            .min_h_0()
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .child(section_heading(
                        "Notes",
                        self.notes.len().to_string(),
                        notes_changed,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(add_note),
            )
            .child(
                Textarea::new(&self.note_input)
                    .accessibility_id("live-note-input")
                    .aria_label("Add a note")
                    .w_full(),
            )
            .child(notes_card);
        if stack_notes {
            notes_pane = notes_pane.w_full().flex_shrink_0();
        } else {
            notes_pane = notes_pane.w(px(280.)).h_full().flex_shrink_0();
        }

        let panes = if stack_notes {
            div()
                .v_flex()
                .items_stretch()
                .gap_4()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .child(transcript_pane)
                .child(notes_pane)
        } else {
            div()
                .h_flex()
                .items_stretch()
                .gap_6()
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .child(transcript_pane)
                .child(notes_pane)
        };

        let page = column(960.).id("live-page").children(self.notice_view(cx))
            .child(top)
            .child(status)
            .children(silence_hint)
            .child(panes);
        let page = if stack_notes {
            page.overflow_y_scroll().track_scroll(&self.live_page_scroll)
        } else {
            page
        };
        let frame = div()
            .relative()
            .h_full()
            .min_h_0()
            .w_full()
            .max_w(px(960.))
            .child(page);
        centered(if stack_notes {
            frame.vertical_scrollbar(&self.live_page_scroll)
        } else {
            frame
        })
    }
}
