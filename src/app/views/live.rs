use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;

const LISTENING_DOT_COUNT: usize = 3;
const NOTE_ENTER_FADE: Duration = Duration::from_millis(240);
const NOTE_COLLAPSE_FADE: Duration = Duration::from_millis(160);

fn rec_dot(elapsed: f64, cx: &mut Context<Tenca>) -> impl IntoElement {
    let opacity = if cx.reduce_motion() {
        1.0
    } else {
        let progress = (elapsed / 1.4).fract() as f32;
        let wave = 1.0 - (2.0 * progress - 1.0).abs();
        1.0 - 0.65 * wave
    };
    div()
        .size(px(10.))
        .rounded_full()
        .flex_shrink_0()
        .bg(cx.theme().danger)
        .opacity(opacity)
}

pub(crate) fn listening_dots(elapsed: f64, animate: bool, cx: &mut App) -> Div {
    let color = cx.theme().primary;
    let mut row = div()
        .h_flex()
        .items_center()
        .gap(px(3.))
        .flex_shrink_0();
    for index in 0..LISTENING_DOT_COUNT {
        let opacity = if animate {
            let shift = index as f64 / LISTENING_DOT_COUNT as f64;
            let phase = ((elapsed / 0.9 + shift) % 1.0) as f32;
            let wave = (phase * std::f32::consts::PI).sin();
            0.25 + 0.75 * wave
        } else {
            0.7
        };
        row = row.child(
            div()
                .size(px(4.))
                .rounded_full()
                .bg(color)
                .opacity(opacity),
        );
    }
    row
}

pub(crate) fn section_heading(
    title: &'static str,
    detail: String,
    glow: f32,
    cx: &mut App,
) -> Div {
    let text = format!("({detail})");
    let mut badge = count_label(text, cx);
    if glow > 0.0 {
        badge = badge.bg(cx.theme().primary.opacity(0.16 * glow));
    }
    div()
        .h_flex()
        .items_center()
        .gap_2()
        .child(section_label(title))
        .child(badge)
}

pub(crate) struct LiveNotesCache {
    tenca: WeakEntity<Tenca>,
    signature: Option<u64>,
    stack_notes: bool,
    notes_height_px: f32,
    animating: bool,
}

impl LiveNotesCache {
    pub(crate) fn new(tenca: WeakEntity<Tenca>) -> Self {
        Self {
            tenca,
            signature: None,
            stack_notes: false,
            notes_height_px: 0.0,
            animating: false,
        }
    }

    pub(crate) fn sync(
        &mut self,
        signature: u64,
        stack_notes: bool,
        notes_height_px: f32,
        animating: bool,
    ) -> bool {
        let notify = self.signature != Some(signature) || animating || self.animating;
        self.signature = Some(signature);
        self.stack_notes = stack_notes;
        self.notes_height_px = notes_height_px;
        self.animating = animating;
        notify
    }
}

impl Render for LiveNotesCache {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let stack_notes = self.stack_notes;
        let notes_height_px = self.notes_height_px;
        self.tenca
            .update(cx, |tenca, cx| {
                tenca.live_notes_pane(stack_notes, notes_height_px, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl Tenca {
    pub(crate) fn live_notes_signature(
        &self,
        stack_notes: bool,
        notes_height_px: f32,
    ) -> u64 {
        use std::hash::{Hash, Hasher};

        let mut hash = std::collections::hash_map::DefaultHasher::new();
        stack_notes.hash(&mut hash);
        notes_height_px.to_bits().hash(&mut hash);
        self.notes.len().hash(&mut hash);
        for note in &self.notes {
            note.at.to_bits().hash(&mut hash);
            note.text.hash(&mut hash);
        }
        self.editing_note.hash(&mut hash);
        self.editing_note_live.hash(&mut hash);
        self.note_edit.is_some().hash(&mut hash);
        self.note_collapse
            .as_ref()
            .map(|collapse| (collapse.index, collapse.live))
            .hash(&mut hash);
        self.note_enter.map(|(index, _)| index).hash(&mut hash);
        hash.finish()
    }

    pub(crate) fn live_notes_pane(
        &mut self,
        stack_notes: bool,
        notes_height_px: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let sample_surface = cx.theme().popover;
        let reduce_motion = cx.reduce_motion();
        let notes_glow = if reduce_motion {
            0.0
        } else {
            self.count_glow("live-notes", self.notes.len())
        };
        let collapsing_note = self
            .note_collapse
            .as_ref()
            .filter(|collapse| collapse.live)
            .map(|collapse| {
                let opacity = self
                    .note_collapse_at
                    .map(|at| {
                        if reduce_motion {
                            0.0
                        } else {
                            let progress = (at.elapsed().as_secs_f32()
                                / NOTE_COLLAPSE_FADE.as_secs_f32())
                                .min(1.0);
                            1.0 - ease_out_cubic(progress)
                        }
                    })
                    .unwrap_or(0.0);
                (collapse.index, opacity)
            });
        let mut note_rows = div().v_flex().gap_1();
        if self.notes.is_empty() {
            note_rows = note_rows.child(
                Label::new("No notes yet")
                    .text_sm()
                    .text_color(muted),
            );
        }
        let entering_note = (!reduce_motion)
            .then(|| self.note_enter)
            .flatten()
            .and_then(|(index, at)| {
                let elapsed = at.elapsed();
                (elapsed < NOTE_ENTER_FADE).then(|| {
                    (
                        index,
                        ease_out_cubic(elapsed.as_secs_f32() / NOTE_ENTER_FADE.as_secs_f32()),
                    )
                })
            });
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
            if let Some((_, opacity)) = collapsing_note.filter(|(at, _)| *at == index) {
                note_rows = note_rows.child(row.opacity(opacity));
            } else if let Some((_, opacity)) = entering_note.filter(|(at, _)| *at == index) {
                note_rows = note_rows.child(row.opacity(opacity));
            } else {
                note_rows = note_rows.child(row);
            }
        }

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
                        notes_glow,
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
        notes_pane.into_any_element()
    }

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
        let border = cx.theme().border;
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

        let reduce_motion = cx.reduce_motion();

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
                    .child(rec_dot(elapsed, cx))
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

        let transcript_width = if stack_notes {
            content_width
        } else {
            (content_width - px(304.)).max(px(0.))
        };
        let row_width = (transcript_width - px(34.)).max(px(0.));
        let width_changed = self.transcript.read(cx).row_width() != row_width;
        let animate_dots = self.transcript.read(cx).is_empty() && !reduce_motion;
        let transcript_motion = self.transcript.read(cx).needs_motion_frame();
        if width_changed || animate_dots || transcript_motion {
            self.transcript.update(cx, |transcript, cx| {
                if width_changed {
                    transcript.set_row_width(row_width);
                }
                if animate_dots {
                    transcript.set_motion_elapsed(elapsed);
                }
                cx.notify();
            });
        }
        let mut transcript_pane = div()
            .v_flex()
            .min_w_0()
            .min_h_0()
            .child(
                self.transcript
                    .clone()
                    .cached(gpui::StyleRefinement::default().size_full()),
            );
        if stack_notes {
            transcript_pane = transcript_pane
                .w_full()
                .h(px(transcript_height_px))
                .flex_shrink_0();
        } else {
            transcript_pane = transcript_pane.flex_1().h_full();
        }

        let notes_signature = self.live_notes_signature(stack_notes, notes_height_px);
        let notes_animating = !reduce_motion
            && (self.note_enter.is_some_and(|(_, at)| at.elapsed() < NOTE_ENTER_FADE)
                || (self.note_collapse_at.is_some_and(|at| at.elapsed() < NOTE_COLLAPSE_FADE)
                    && self.note_collapse.as_ref().is_some_and(|collapse| collapse.live))
                || self.count_pulse_active("live-notes"));
        self.notes_view.update(cx, |view, cx| {
            if view.sync(
                notes_signature,
                stack_notes,
                notes_height_px,
                notes_animating,
            ) {
                cx.notify();
            }
        });
        let notes_pane = if stack_notes {
            self.notes_view.clone().into_any_element()
        } else {
            self.notes_view
                .clone()
                .cached(
                    gpui::StyleRefinement::default()
                        .w(px(280.))
                        .h_full()
                        .flex_shrink_0(),
                )
                .into_any_element()
        };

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
