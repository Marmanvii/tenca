//! Live transcript rows. Only the rows in view are mounted, so audio meter ticks and long meetings stay cheap.

use std::rc::Rc;

use gpui::Animation;
use gpui_kit::base::{v_virtual_list, VirtualListScrollHandle};

use crate::app::prelude::*;
use crate::app::views::live::{listening_dots, section_heading};
use crate::app::views::*;

const LINE_FADE: Duration = Duration::from_millis(240);

pub(crate) struct LiveTranscript {
    mode: TranscriptionMode,
    lines: Vec<Line>,
    fading_lines: Vec<(usize, std::time::Instant)>,
    row_width: Pixels,
    measured_width: Pixels,
    measured_count: usize,
    sizes: Rc<Vec<gpui::Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    auto_scroll: bool,
}

impl LiveTranscript {
    pub(crate) fn new() -> Self {
        Self {
            mode: TranscriptionMode::Streaming,
            lines: Vec::new(),
            fading_lines: Vec::new(),
            row_width: px(0.),
            measured_width: px(0.),
            measured_count: 0,
            sizes: Rc::new(Vec::new()),
            scroll: VirtualListScrollHandle::new(),
            auto_scroll: true,
        }
    }

    pub(crate) fn reset(&mut self, mode: TranscriptionMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.lines.clear();
        self.fading_lines.clear();
        self.measured_count = 0;
        self.sizes = Rc::new(Vec::new());
        self.scroll = VirtualListScrollHandle::new();
        self.auto_scroll = true;
        cx.notify();
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.lines.clear();
        self.fading_lines.clear();
        self.measured_count = 0;
        self.sizes = Rc::new(Vec::new());
        cx.notify();
    }

    pub(crate) fn set_row_width(&mut self, width: Pixels) {
        self.row_width = width.max(px(0.));
    }

    pub(crate) fn push(&mut self, line: Line, cx: &mut Context<Self>) {
        self.auto_scroll =
            self.scroll.max_offset().y + self.scroll.offset().y <= px(24.);
        let now = std::time::Instant::now();
        self.fading_lines
            .retain(|(_, started)| now.duration_since(*started) < LINE_FADE);
        self.fading_lines.push((self.lines.len(), now));
        self.lines.push(line);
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
        if self.auto_scroll && !self.lines.is_empty() {
            self.scroll
                .scroll_to_item(self.lines.len() - 1, ScrollStrategy::Bottom);
        }
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let sample_surface = cx.theme().popover;

        let rows = v_virtual_list(
            cx.entity(),
            "live-transcript-rows",
            self.sizes.clone(),
            |this, range, _, cx| {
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
                    let fading = this.fading_lines.iter().any(|(fading, started)| {
                        *fading == index && now.duration_since(*started) < LINE_FADE
                    });
                    if fading {
                        items.push(
                            row.with_animation(
                                ("live-line-enter", index),
                                Animation::new(LINE_FADE)
                                    .with_easing(ease_out_cubic)
                                    .with_max_fps(60.0),
                                |row, delta| row.opacity(delta),
                            )
                            .into_any_element(),
                        );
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
        let line_detail = format!(
            "{line_count} {}",
            if line_count == 1 { "line" } else { "lines" }
        );
        let batch_badge = (self.mode == TranscriptionMode::Batch).then(|| {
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
            .child(section_heading("Transcript", line_detail, line_count > 0, cx))
            .children(batch_badge)
            .child(div().flex_1())
            .children((!at_bottom && !self.lines.is_empty()).then(|| {
                Button::new("jump-latest")
                    .accessibility_id("jump-to-latest")
                    .ghost()
                    .compact()
                    .label("Jump to latest")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.lines.is_empty() {
                            this.scroll.scroll_to_item(
                                this.lines.len() - 1,
                                ScrollStrategy::Bottom,
                            );
                        }
                        this.auto_scroll = true;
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
                    .child(div().pt(px(6.)).child(listening_dots(cx)))
                    .child(
                        Label::new(match self.mode {
                            TranscriptionMode::Streaming => "Listening for speech…",
                            TranscriptionMode::Batch => {
                                "Recording. Transcript appears when you stop."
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
            .rounded_lg()
            .border_1()
            .border_color(border)
            .bg(sample_surface)
            .overflow_hidden()
            .child(body.vertical_scrollbar(&self.scroll));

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
