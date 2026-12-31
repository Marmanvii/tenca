use crate::app::chat::chat_error_text;
use crate::app::prelude::*;
use crate::app::*;
use std::sync::{Arc, Mutex};
use tenca::tr;

impl Tenca {
    pub(crate) fn live_chat_dock(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let configured = summarize::configured(&self.config.summary);
        let line_count = self.transcript.read(cx).lines().len();
        let has_lines = line_count > 0;
        let busy = self.live_chat_pending.is_some();
        let input_text = self.live_chat_input.read(cx).value().trim().to_string();
        let can_send = configured && has_lines && !busy && !input_text.is_empty();
        let input_disabled = !configured || !has_lines;
        let muted = cx.theme().muted_foreground;
        let primary = cx.theme().primary;
        let border = cx.theme().border;
        let mono = cx.theme().mono_font_family.clone();
        let thread = self.live_chat.clone();
        let pending = self.live_chat_pending.clone();
        let error = self.live_chat_error.clone();

        let mut header = div()
            .h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(
                Icon::new(IconName::Sparkles)
                    .size(px(14.))
                    .text_color(primary),
            )
            .child(
                Label::new(tr!("Ask the transcript"))
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
            );
        if line_count > 0 {
            let scope = if line_count == 1 {
                tr!("{count} line", count = line_count)
            } else {
                tr!("{count} lines", count = line_count)
            };
            header = header.child(
                Label::new(scope)
                    .text_xs()
                    .font_family(mono)
                    .text_color(muted),
            );
        }

        let mut rows: Vec<AnyElement> = Vec::new();
        if !configured {
            rows.push(
                Label::new(tr!("Set a summary endpoint and model in Settings to use chat."))
                    .text_xs()
                    .text_color(muted)
                    .line_height(rems(1.4))
                    .into_any_element(),
            );
        } else if !has_lines {
            rows.push(
                Label::new(tr!("Chat becomes available once transcription starts."))
                    .text_xs()
                    .text_color(muted)
                    .line_height(rems(1.4))
                    .into_any_element(),
            );
        } else if thread.messages.is_empty() && pending.is_none() && error.is_none() {
            rows.push(
                Label::new(tr!("Ask anything about what has been transcribed so far."))
                    .text_xs()
                    .text_color(muted)
                    .line_height(rems(1.4))
                    .into_any_element(),
            );
        }
        for (index, message) in thread.messages.iter().enumerate() {
            match message.role {
                chat_core::ChatRole::User => {
                    rows.push(live_user_bubble(message.content.clone(), cx));
                }
                chat_core::ChatRole::Assistant => {
                    rows.push(live_assistant_bubble(
                        format!("live-chat-md-{index}"),
                        message.content.clone(),
                        false,
                        cx,
                    ));
                }
            }
        }
        if let Some(pending) = &pending {
            rows.push(live_user_bubble(pending.question.clone(), cx));
            if pending.answer.trim().is_empty() {
                rows.push(live_thinking_row(cx));
            } else {
                rows.push(live_assistant_bubble(
                    "live-chat-md-stream".to_string(),
                    pending.answer.clone(),
                    true,
                    cx,
                ));
            }
        }
        if let Some(error) = &error {
            rows.push(live_user_bubble(error.question.clone(), cx));
            rows.push(live_error_row(error, cx));
        }

        let thread_area = div()
            .relative()
            .w_full()
            .child(
                div()
                    .id("live-chat-scroll")
                    .w_full()
                    .max_h(px(112.))
                    .overflow_y_scroll()
                    .track_scroll(&self.live_chat_scroll)
                    .child(div().v_flex().gap_2().w_full().children(rows)),
            )
            .vertical_scrollbar(&self.live_chat_scroll);

        let send = Button::new("live-chat-send")
            .accessibility_id("live-chat-send")
            .primary()
            .compact()
            .h(px(36.))
            .icon(IconName::Send)
            .label(tr!("Send"))
            .disabled(!can_send)
            .on_click(cx.listener(|this, _, window, cx| this.send_live_chat(window, cx)));
        let composer = div()
            .h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(
                div()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .bg(cx.theme().background)
                    .px_2()
                    .child(
                        Textarea::new(&self.live_chat_input)
                            .accessibility_id("live-chat-input")
                            .aria_label(tr!("Ask about what has been transcribed…"))
                            .appearance(false)
                            .bordered(false)
                            .disabled(input_disabled)
                            .h(px(34.))
                            .w_full(),
                    ),
            )
            .child(send);

        div()
            .v_flex()
            .gap_1()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(border)
            .bg(cx.theme().muted.opacity(0.18))
            .px_3()
            .pt_2()
            .pb_2()
            .child(header)
            .child(thread_area)
            .child(composer)
            .into_any_element()
    }
}

fn live_user_bubble(text: String, cx: &mut Context<Tenca>) -> AnyElement {
    div()
        .w_full()
        .h_flex()
        .justify_end()
        .child(
            div()
                .max_w(px(480.))
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().muted)
                .px_3()
                .py_2()
                .child(
                    Label::new(text)
                        .text_sm()
                        .line_height(rems(1.4))
                        .selectable(true),
                ),
        )
        .into_any_element()
}

fn live_assistant_bubble(
    id: String,
    text: String,
    stream_fade: bool,
    cx: &mut Context<Tenca>,
) -> AnyElement {
    let primary = cx.theme().primary;
    div()
        .w_full()
        .h_flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_shrink_0()
                .size(px(20.))
                .rounded_md()
                .bg(primary.opacity(0.10))
                .h_flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Sparkles)
                        .size(px(12.))
                        .text_color(primary),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(live_answer_text_view(id, &text, stream_fade, cx)),
        )
        .into_any_element()
}

fn live_thinking_row(cx: &mut Context<Tenca>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .w_full()
        .h_flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_shrink_0()
                .size(px(20.))
                .rounded_md()
                .bg(cx.theme().primary.opacity(0.10))
                .h_flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Sparkles)
                        .size(px(12.))
                        .text_color(cx.theme().primary),
                ),
        )
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(Spinner::new().icon(IconName::LoaderCircle).color(muted))
                .child(Label::new(tr!("Thinking…")).text_sm().text_color(muted)),
        )
        .into_any_element()
}

fn live_error_row(error: &LiveChatFailure, cx: &mut Context<Tenca>) -> AnyElement {
    let danger = cx.theme().danger;
    div()
        .w_full()
        .h_flex()
        .items_start()
        .gap_2()
        .child(
            Icon::new(IconName::CircleAlert)
                .flex_shrink_0()
                .size(px(14.))
                .text_color(danger),
        )
        .child(
            div().flex_1().min_w_0().child(
                Label::new(chat_error_text(&error.kind))
                    .text_sm()
                    .text_color(danger)
                    .line_height(rems(1.4)),
            ),
        )
        .child(
            Button::new("live-chat-retry")
                .accessibility_id("live-chat-retry")
                .ghost()
                .compact()
                .flex_shrink_0()
                .icon(IconName::RotateCcw)
                .label(tr!("Retry"))
                .on_click(cx.listener(|this, _, _, cx| this.retry_live_chat(cx))),
        )
        .into_any_element()
}

fn live_answer_text_view(
    id: String,
    text: &str,
    stream_fade: bool,
    cx: &mut Context<Tenca>,
) -> AnyElement {
    let display = chat_core::link_time_citations(text);
    let view = TextView::markdown(id.clone(), display)
        .selectable(true)
        .scrollable(false)
        .stream_fade(stream_fade)
        .text_sm()
        .line_height(rems(1.45))
        .w_full()
        .min_w_0();
    let weak = cx.weak_entity();
    let hovered = Arc::new(Mutex::new(None::<f64>));
    let hovered_hover = hovered.clone();
    let hovered_click = hovered.clone();
    let hovered_up = hovered.clone();
    let down_pos = Arc::new(Mutex::new(None::<Point<Pixels>>));
    let down_down = down_pos.clone();
    let down_up = down_pos.clone();
    let weak_click = weak.clone();
    let view = view
        .on_link_hover(move |url, _, _| {
            let value = url.and_then(|url| chat_core::parse_time_link(url.as_ref()));
            if let Ok(mut slot) = hovered_hover.lock() {
                *slot = value;
            }
        })
        .on_link_click(move |url: &gpui::SharedString, _, _, cx| {
            if let Ok(mut slot) = hovered_click.lock() {
                *slot = None;
            }
            if let Some(at) = chat_core::parse_time_link(url.as_ref()) {
                let _ = weak_click.update(cx, |this, cx| this.live_seek_to_time(at, cx));
            } else {
                cx.open_url(url.as_ref());
            }
        });
    div()
        .id(format!("live-chat-answer-wrap-{id}"))
        .w_full()
        .min_w_0()
        .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, _| {
            if let Ok(mut slot) = down_down.lock() {
                *slot = Some(event.position);
            }
        })
        .on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, _, cx| {
            let start = down_up.lock().ok().and_then(|mut slot| slot.take());
            let Some(start) = start else {
                return;
            };
            let dx = (start.x - event.position.x).as_f32().abs();
            let dy = (start.y - event.position.y).as_f32().abs();
            if dx > 4.0 || dy > 4.0 {
                return;
            }
            let at = hovered_up.lock().ok().and_then(|mut slot| slot.take());
            if let Some(at) = at {
                let _ = weak.update(cx, |this, cx| this.live_seek_to_time(at, cx));
            }
        })
        .child(view)
        .into_any_element()
}
