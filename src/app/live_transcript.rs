//! Live transcript rows. Only the rows in view are mounted, so audio meter ticks and long meetings stay cheap.

use std::rc::Rc;

use gpui_kit::base::{v_virtual_list, VirtualListScrollHandle};

use crate::app::prelude::*;
use crate::app::views::live::listening_dots;
use crate::app::views::*;
use crate::app::COUNT_PULSE_DURATION;
use tenca::tr;

const LINE_FADE: Duration = Duration::from_millis(240);

pub(crate) struct LiveTranscript {
    mode: TranscriptionMode,
    lines: Vec<Line>,
    fading_lines: Vec<(usize, std::time::Instant)>,
    count_pulse_at: Option<std::time::Instant>,
    row_width: Pixels,
    measured_width: Pixels,
    measured_count: usize,
    sizes: Rc<Vec<gpui::Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    auto_scroll: bool,
    needs_scroll: bool,
    listening_since: std::time::Instant,
    rendered_motion: bool,
}

impl LiveTranscript {
    pub(crate) fn new() -> Self {
        Self {
            mode: TranscriptionMode::Streaming,
            lines: Vec::new(),
            fading_lines: Vec::new(),
            count_pulse_at: None,
            row_width: px(0.),
            measured_width: px(0.),
            measured_count: 0,
            sizes: Rc::new(Vec::new()),
            scroll: VirtualListScrollHandle::new(),
            auto_scroll: true,
            needs_scroll: false,
            listening_since: std::time::Instant::now(),
            rendered_motion: false,
        }
    }

    pub(crate) fn reset(&mut self, mode: TranscriptionMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.lines.clear();
        self.fading_lines.clear();
        self.count_pulse_at = None;
        self.measured_count = 0;
        self.sizes = Rc::new(Vec::new());
        self.scroll = VirtualListScrollHandle::new();
        self.auto_scroll = true;
        self.needs_scroll = true;
        self.listening_since = std::time::Instant::now();
        self.rendered_motion = false;
        cx.notify();
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        self.fading_lines.clear();
        self.count_pulse_at = None;
        self.measured_count = 0;
        self.sizes = Rc::new(Vec::new());
        self.needs_scroll = false;
        cx.notify();
    }

    pub(crate) fn row_width(&self) -> Pixels {
        self.row_width
    }

    pub(crate) fn has_motion(&self, now: std::time::Instant) -> bool {
        self.fading_lines
            .iter()
            .any(|(_, started)| now.duration_since(*started) < LINE_FADE)
            || self
                .count_pulse_at
                .is_some_and(|started| now.duration_since(started) < COUNT_PULSE_DURATION)
    }

    pub(crate) fn wants_frames(&self, now: std::time::Instant, reduce_motion: bool) -> bool {
        if reduce_motion {
            return false;
        }
        self.lines.is_empty() || self.has_motion(now) || self.rendered_motion
    }

    pub(crate) fn set_row_width(&mut self, width: Pixels) {
        let width = width.max(px(0.));
        if self.row_width == width {
            return;
        }
        self.row_width = width;
        if self.auto_scroll {
            self.needs_scroll = true;
        }
    }

    pub(crate) fn scroll_to_time(&mut self, at: f64, cx: &mut Context<Self>) {
        if self.lines.is_empty() {
            return;
        }
        let target_second = at.max(0.0) as u64;
        let index = self
            .lines
            .iter()
            .position(|line| line.at.max(0.0) as u64 == target_second)
            .or_else(|| {
                self.lines
                    .iter()
                    .enumerate()
                    .min_by(|(_, left), (_, right)| {
                        (left.at - at)
                            .abs()
                            .partial_cmp(&(right.at - at).abs())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|(index, _)| index)
            })
            .unwrap_or(0);
        self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        self.auto_scroll = false;
        self.needs_scroll = false;
        cx.notify();
    }

    pub(crate) fn push(&mut self, line: Line, cx: &mut Context<Self>) {
        self.auto_scroll = self.scroll.max_offset().y + self.scroll.offset().y <= px(24.);
        let now = std::time::Instant::now();
        self.fading_lines
            .retain(|(_, started)| now.duration_since(*started) < LINE_FADE);
        self.fading_lines.push((self.lines.len(), now));
        self.count_pulse_at = Some(now);
        self.lines.push(line);
        if self.auto_scroll {
            self.needs_scroll = true;
        }
        cx.notify();
    }

    pub(crate) fn lines(&self) -> &[Line] {
        &self.lines
    }

    fn measure_new_rows(&mut self, window: &mut Window, cx: &mut App) {
        if self.measured_width != self.row_width {
            self.measured_width = self.row_width;
            self.measured_count = 0;
            self.sizes = Rc::new(Vec::new());
        }
        while self.measured_count < self.lines.len() {
            let index = self.measured_count;
            let line = &self.lines[index];
            let mut element = div()
                .w_full()
                .child(line_row(
                    format!("measure-live-line-{index}"),
                    line.channel,
                    line.speaker,
                    line.at,
                    &line.text,
                    false,
                    cx,
                    None,
                    None,
                ))
                .into_any_element();
            let measured = element.layout_as_root(
                gpui::size(
                    AvailableSpace::Definite(self.row_width),
                    AvailableSpace::MinContent,
                ),
                window,
                cx,
            );
            Rc::make_mut(&mut self.sizes).push(gpui::size(self.row_width, measured.height));
            self.measured_count += 1;
        }
    }
}

impl Render for LiveTranscript {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.measure_new_rows(window, cx);
        if self.auto_scroll && self.needs_scroll && !self.lines.is_empty() {
            self.scroll
                .scroll_to_item(self.lines.len() - 1, ScrollStrategy::Bottom);
            self.needs_scroll = false;
        }
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let reduce_motion = cx.reduce_motion();

        let rows = v_virtual_list(
            cx.entity(),
            "live-transcript-rows",
            self.sizes.clone(),
            move |this, range, _, cx| {
                let mut items: Vec<AnyElement> = Vec::with_capacity(range.len());
                let now = std::time::Instant::now();
                for index in range {
                    let Some(line) = this.lines.get(index) else {
                        continue;
                    };
                    let row = div().id(("live-line", index)).w_full().child(line_row(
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
                    let fade = this.fading_lines.iter().find_map(|(fading, started)| {
                        (*fading == index).then(|| now.duration_since(*started))
                    });
                    if let Some(elapsed) =
                        fade.filter(|elapsed| !reduce_motion && *elapsed < LINE_FADE)
                    {
                        let progress = elapsed.as_secs_f32() / LINE_FADE.as_secs_f32();
                        items.push(row.opacity(ease_out_cubic(progress)).into_any_element());
                    } else {
                        items.push(row.into_any_element());
                    }
                }
                items
            },
        )
        .track_scroll(&self.scroll)
        .px_4()
        .py_3();

        let at_bottom = self.scroll.max_offset().y + self.scroll.offset().y <= px(24.);
        let line_count = self.lines.len();
        let line_detail = if line_count == 1 {
            tr!("{count} line", count = line_count)
        } else {
            tr!("{count} lines", count = line_count)
        };
        let batch_badge = (self.mode == TranscriptionMode::Batch).then(|| {
            div()
                .rounded_full()
                .border_1()
                .border_color(border)
                .bg(cx.theme().muted)
                .px_2()
                .py(px(1.))
                .child(
                    Label::new(tr!("Transcript after stop"))
                        .text_xs()
                        .text_color(muted),
                )
        });
        let count_glow = if reduce_motion {
            0.0
        } else {
            self.count_pulse_at
                .map(|started| started.elapsed())
                .filter(|elapsed| *elapsed < COUNT_PULSE_DURATION)
                .map(|elapsed| {
                    1.0 - ease_out_cubic(elapsed.as_secs_f32() / COUNT_PULSE_DURATION.as_secs_f32())
                })
                .unwrap_or(0.0)
        };
        let mut count_badge = count_label(line_detail, cx);
        if count_glow > 0.0 {
            count_badge = count_badge.bg(cx.theme().primary.opacity(0.16 * count_glow));
        }
        let transcript_header = div()
            .h_flex()
            .items_center()
            .gap_3()
            .w_full()
            .h(px(PANE_HEADER_HEIGHT))
            .px(px(16.))
            .border_b_1()
            .border_color(border)
            .child(section_label(tr!("Transcript")))
            .child(count_badge)
            .children(batch_badge)
            .child(div().flex_1())
            .children((!at_bottom && !self.lines.is_empty()).then(|| {
                Button::new("jump-latest")
                    .accessibility_id("jump-to-latest")
                    .ghost()
                    .compact()
                    .label(tr!("Jump to latest"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.lines.is_empty() {
                            this.scroll
                                .scroll_to_item(this.lines.len() - 1, ScrollStrategy::Bottom);
                        }
                        this.auto_scroll = true;
                        this.needs_scroll = false;
                        cx.notify();
                    }))
            }));

        let mut body = div().relative().flex_1().min_h_0().w_full();
        if self.lines.is_empty() {
            body = body.child(
                div()
                    .h_flex()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .px_4()
                    .py_3()
                    .child(div().pt(px(6.)).child(listening_dots(
                        self.listening_since.elapsed().as_secs_f64(),
                        !cx.reduce_motion(),
                        cx,
                    )))
                    .child(
                        Label::new(match self.mode {
                            TranscriptionMode::Streaming => tr!("Listening for speech…"),
                            TranscriptionMode::Batch => {
                                tr!("Recording. Transcript appears when you stop.")
                            }
                        })
                        .text_sm()
                        .text_color(muted)
                        .flex_1(),
                    ),
            );
        } else {
            body = body.child(rows);
        }
        let transcript_card = div()
            .v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .child(body.vertical_scrollbar(&self.scroll));

        self.rendered_motion = !reduce_motion && self.has_motion(std::time::Instant::now());
        div()
            .v_flex()
            .size_full()
            .min_h_0()
            .min_w_0()
            .gap_3()
            .child(transcript_header)
            .child(transcript_card)
    }
}
