use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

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
    listening_dots_colored(elapsed, animate, color, cx)
}

pub(crate) fn listening_dots_colored(
    elapsed: f64,
    animate: bool,
    color: gpui::Hsla,
    _cx: &mut App,
) -> Div {
    let mut row = div().h_flex().items_center().gap(px(3.)).flex_shrink_0();
    for index in 0..LISTENING_DOT_COUNT {
        let opacity = if animate {
            let shift = index as f64 / LISTENING_DOT_COUNT as f64;
            let phase = ((elapsed / 0.9 + shift) % 1.0) as f32;
            let wave = (phase * std::f32::consts::PI).sin();
            0.25 + 0.75 * wave
        } else {
            0.7
        };
        row = row.child(div().size(px(4.)).rounded_full().bg(color).opacity(opacity));
    }
    row
}

pub(crate) fn section_heading(
    title: impl Into<SharedString>,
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
}

impl LiveNotesCache {
    pub(crate) fn new(tenca: WeakEntity<Tenca>) -> Self {
        Self {
            tenca,
            signature: None,
            stack_notes: false,
            notes_height_px: 0.0,
        }
    }

    pub(crate) fn sync(&mut self, signature: u64, stack_notes: bool, notes_height_px: f32) -> bool {
        let notify = self.signature != Some(signature);
        self.signature = Some(signature);
        self.stack_notes = stack_notes;
        self.notes_height_px = notes_height_px;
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
    pub(crate) fn notes_motion_active(&self, reduce_motion: bool) -> bool {
        !reduce_motion
            && (self
                .note_enter
                .is_some_and(|(_, at)| at.elapsed() < NOTE_ENTER_FADE)
                || (self
                    .note_collapse_at
                    .is_some_and(|at| at.elapsed() < NOTE_COLLAPSE_FADE)
                    && self
                        .note_collapse
                        .as_ref()
                        .is_some_and(|collapse| collapse.live))
                || self.count_pulse_active("live-notes"))
    }

    pub(crate) fn live_notes_signature(&self, stack_notes: bool, notes_height_px: f32) -> u64 {
        use std::hash::{Hash, Hasher};

        let mut hash = std::collections::hash_map::DefaultHasher::new();
        stack_notes.hash(&mut hash);
        notes_height_px.to_bits().hash(&mut hash);
        tenca::i18n::language().hash(&mut hash);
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
            note_rows =
                note_rows.child(Label::new(tr!("No notes yet")).text_sm().text_color(muted));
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
            let row =
                div()
                    .w_full()
                    .child(live_note_row(format!("live-note-{index}"), index, note, cx));
            if let Some((_, opacity)) = collapsing_note.filter(|(at, _)| *at == index) {
                note_rows = note_rows.child(row.opacity(opacity));
            } else if let Some((_, opacity)) = entering_note.filter(|(at, _)| *at == index) {
                note_rows = note_rows.child(row.opacity(opacity));
            } else {
                note_rows = note_rows.child(row);
            }
        }

        let notes_list = div()
            .id("live-notes")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .px(px(14.))
            .py(px(10.))
            .child(note_rows);

        let composer = div()
            .v_flex()
            .gap_1()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(border)
            .px(px(14.))
            .pt(px(10.))
            .pb(px(10.))
            .child(
                Textarea::new(&self.note_input)
                    .accessibility_id("live-note-input")
                    .aria_label(tr!("Add a note"))
                    .w_full(),
            )
            .child(
                Label::new(tr!("Enter saves, Shift+Enter adds a line"))
                    .text_xs()
                    .text_color(muted),
            );

        let mut notes_pane = div()
            .v_flex()
            .min_h_0()
            .w_full()
            .h_full()
            .bg(cx.theme().background.opacity(0.55))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .h(px(PANE_HEADER_HEIGHT))
                    .px(px(14.))
                    .border_b_1()
                    .border_color(border)
                    .child(section_heading(
                        tr!("Notes"),
                        self.notes.len().to_string(),
                        notes_glow,
                        cx,
                    )),
            )
            .child(notes_list)
            .child(composer);
        if stack_notes {
            notes_pane = notes_pane.h(px(notes_height_px)).flex_shrink_0();
        }
        notes_pane.into_any_element()
    }

    pub(crate) fn live_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.ensure_live_ticker(window, cx);
        if self.note_focus_pending {
            self.note_focus_pending = false;
            let focus = self.note_input.read(cx).focus_handle(cx);
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
            });
        }
        if self.live_chat_clear_pending {
            self.live_chat_clear_pending = false;
            let input = self.live_chat_input.clone();
            window.defer(cx, move |window, cx| {
                input.update(cx, |state, cx| state.set_value("", window, cx));
            });
        }
        let elapsed = self
            .started
            .map(|at| at.elapsed().as_secs_f64())
            .unwrap_or(0.0);
        let elapsed_text = clock(elapsed);
        let session_title = self
            .session
            .as_ref()
            .map(|session| session.display_title())
            .unwrap_or_else(|| tr!("Meeting"));
        let subtitle = tr!("Saving to Documents/Tenca");
        let meters = self.meters.clone();
        let border = cx.theme().border;
        let streaming = self.config.transcription_mode == TranscriptionMode::Streaming;
        let dark = Theme::global(cx).is_dark();
        let strip_bg = if dark {
            cx.theme().muted
        } else {
            cx.theme().foreground
        };
        let strip_fg = if dark {
            cx.theme().foreground
        } else {
            cx.theme().background
        };
        let strip_muted = if dark {
            cx.theme().muted_foreground
        } else {
            cx.theme().accent
        };
        let strip_divider = strip_fg.opacity(0.14);
        let listening_color = if dark {
            cx.theme().primary
        } else {
            cx.theme().accent
        };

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
        let transcript_height_px = (viewport_height * 0.5).clamp(320.0, 440.0);
        let notes_height_px = (viewport_height * 0.34).clamp(200.0, 280.0);

        let stop_shortcut = if platform::MACOS { "⌘." } else { "Ctrl ." };
        let stop_tip = if self.config.transcription_mode == TranscriptionMode::Batch {
            tr!(
                "Stop recording and transcribe ({shortcut})",
                shortcut = stop_shortcut
            )
        } else {
            tr!("Stop recording ({shortcut})", shortcut = stop_shortcut)
        };
        let stop = Button::new("stop")
            .accessibility_id("stop-recording")
            .danger()
            .icon(IconName::Square)
            .label(tr!("Stop recording"))
            .tooltip(stop_tip)
            .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx)));

        let top = div()
            .w_full()
            .flex_shrink_0()
            .child(page_heading(
                IconName::Mic,
                session_title,
                subtitle,
                stop,
                cx,
            ));

        let mut status = div()
            .h_flex()
            .items_center()
            .gap_3()
            .w_full()
            .flex_shrink_0()
            .rounded(px(12.))
            .bg(strip_bg)
            .px(px(18.))
            .py(px(10.))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(rec_dot(elapsed, cx))
                    .child(
                        Label::new(tr!("Recording"))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(strip_muted),
                    )
                    .child(
                        div()
                            .id("live-recording-time")
                            .role(gpui::Role::Label)
                            .aria_label(tr!("Recording time"))
                            .aria_value(elapsed_text.clone())
                            .child(
                                Label::new(elapsed_text)
                                    .text_xl()
                                    .line_height(rems(1.5))
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(strip_fg),
                            ),
                    ),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(26.))
                    .flex_shrink_0()
                    .bg(strip_divider),
            )
            .child(
                Label::new(if streaming {
                    tr!("Streaming")
                } else {
                    tr!("Batch")
                })
                .text_xs()
                .text_color(strip_muted),
            )
            .child(
                div()
                    .w(px(1.))
                    .h(px(26.))
                    .flex_shrink_0()
                    .bg(strip_divider),
            );
        if let Some(meters) = meters {
            status = status.child(meters);
        }
        if !stack_notes {
            let live_status = if streaming {
                div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(listening_dots_colored(
                        elapsed,
                        !cx.reduce_motion(),
                        listening_color,
                        cx,
                    ))
                    .child(
                        Label::new(tr!("Listening for speech…"))
                            .text_xs()
                            .text_color(strip_muted),
                    )
                    .into_any_element()
            } else {
                Label::new(tr!("Transcript after stop"))
                    .text_xs()
                    .text_color(strip_muted)
                    .into_any_element()
            };
            status = status.child(live_status);
        }

        let silence_hint = self.mic_silent.then(|| {
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .flex_shrink_0()
                .rounded(concentric(8., 12.))
                .border_1()
                .border_color(cx.theme().danger.opacity(0.28))
                .bg(cx.theme().danger.opacity(0.06))
                .px_3()
                .py_2()
                .child(Icon::new(IconName::CircleAlert).text_color(cx.theme().danger))
                .child(
                    Label::new(tr!(
                        "No microphone signal. Check the input device or permissions."
                    ))
                    .text_sm()
                    .flex_1(),
                )
                .child(if let Some(url) = preflight::MIC_SETTINGS {
                    Button::new("mic-settings")
                        .accessibility_id("microphone-settings")
                        .outline()
                        .compact()
                        .label(tr!("Open Settings"))
                        .on_click(move |_, _, _| platform::open(url))
                        .into_any_element()
                } else {
                    Button::new("mic-settings")
                        .accessibility_id("microphone-settings")
                        .outline()
                        .compact()
                        .label(tr!("Open Settings"))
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
        if self.transcript.read(cx).row_width() != row_width {
            self.transcript.update(cx, |transcript, cx| {
                transcript.set_row_width(row_width);
                cx.notify();
            });
        }
        let mut transcript_col = div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .child(
                        self.transcript
                            .clone()
                            .cached(gpui::StyleRefinement::default().size_full()),
                    ),
            );
        if streaming {
            transcript_col = transcript_col.child(self.live_chat_dock(cx));
        }
        if stack_notes {
            transcript_col = transcript_col
                .w_full()
                .h(px(transcript_height_px))
                .flex_shrink_0();
        }

        let notes_signature = self.live_notes_signature(stack_notes, notes_height_px);
        self.notes_view.update(cx, |view, cx| {
            if view.sync(notes_signature, stack_notes, notes_height_px) {
                cx.notify();
            }
        });

        let panes = if stack_notes {
            let notes_pane = self.notes_view.clone().into_any_element();
            div()
                .v_flex()
                .items_stretch()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(cx.theme().popover)
                .overflow_hidden()
                .child(transcript_col)
                .child(
                    div()
                        .w_full()
                        .border_t_1()
                        .border_color(border)
                        .child(notes_pane),
                )
        } else {
            let notes_pane = self
                .notes_view
                .clone()
                .cached(gpui::StyleRefinement::default().size_full());
            div()
                .h_flex()
                .items_stretch()
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .rounded(px(12.))
                .border_1()
                .border_color(border)
                .bg(cx.theme().popover)
                .overflow_hidden()
                .child(transcript_col)
                .child(
                    div()
                        .h_full()
                        .w(px(304.))
                        .flex_shrink_0()
                        .border_l_1()
                        .border_color(border)
                        .child(notes_pane),
                )
        };

        let page = column(960.)
            .id("live-page")
            .child(top)
            .child(status)
            .children(silence_hint)
            .child(panes);
        let page = if stack_notes {
            page.overflow_y_scroll()
                .track_scroll(&self.live_page_scroll)
        } else {
            page.h_full()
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
