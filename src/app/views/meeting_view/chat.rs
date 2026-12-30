use crate::app::chat::chat_error_text;
use crate::app::prelude::*;
use crate::app::views::ease_out_cubic;
use crate::app::*;
use gpui::Animation;
use std::sync::{Arc, Mutex};
use tenca::tr;

impl Tenca {
    pub(crate) fn meeting_chat(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thread = self.chats.get(path).cloned().unwrap_or_default();
        let store_error = self.chat_load_errors.get(path).cloned();
        let pending = self
            .chat_pending
            .as_ref()
            .filter(|pending| pending.path == path)
            .cloned();
        let error = self
            .chat_error
            .as_ref()
            .filter(|failure| failure.path == path)
            .cloned();
        let configured = summarize::configured(&self.config.summary);
        let has_context = self
            .viewing
            .as_ref()
            .is_some_and(|open| chat_core::has_context(&open.meeting));
        let busy = self.chat_pending.is_some();
        let history_open = self.chat_history_open;
        let clear_confirm = self.chat_clear_confirm;
        let input_text = self.chat_input.read(cx).value().trim().to_string();
        let can_send =
            configured && has_context && store_error.is_none() && !busy && !input_text.is_empty();
        let input_disabled = !has_context || store_error.is_some();

        if !self.chat_open {
            let focus = window
                .use_keyed_state("chat-dock-open-focus", cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            let primary = cx.theme().primary;
            let muted = cx.theme().muted_foreground;
            let hover_bg = cx.theme().muted.opacity(0.35);
            let focus_bg = cx.theme().muted.opacity(0.55);
            let mut dock = div()
                .v_flex()
                .w_full()
                .flex_shrink_0()
                .border_t_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().muted.opacity(0.28))
                .child(
                    div()
                        .id("chat-dock-open")
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .px_3()
                        .pt_2()
                        .pb_1()
                        .cursor_pointer()
                        .track_focus(&focus)
                        .tab_index(0)
                        .role(gpui::Role::Button)
                        .aria_label(tr!("Ask about this meeting"))
                        .aria_expanded(false)
                        .hover(move |style| style.bg(hover_bg))
                        .focus_visible(move |style| style.bg(focus_bg))
                        .on_click(cx.listener(|this, _, window, cx| this.open_chat(window, cx)))
                        .child(
                            Icon::new(IconName::Sparkles)
                                .size(px(15.))
                                .text_color(primary),
                        )
                        .child(
                            Label::new(tr!("Ask about this meeting"))
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Label::new(tr!(
                                    "Answers use the transcript, notes and summary"
                                ))
                                .text_xs()
                                .text_color(muted)
                                .truncate(),
                            ),
                        )
                        .child(
                            Icon::new(IconName::ChevronUp)
                                .size(px(13.))
                                .text_color(muted),
                        ),
                );
            if !configured {
                dock = dock.child(setup_block(cx));
            }
            return dock
                .child(self.chat_composer(cx, can_send, input_disabled, false))
                .into_any_element();
        }

        let scroll_max =
            px(((window.viewport_size().height.as_f32() - 540.).clamp(180., 420.) - 110.).max(70.));
        let last_answer = thread.last_assistant_text().map(chat_core::plain_text);

        let mut preview_area: Option<AnyElement> = None;
        if history_open {
            preview_area = None;
        } else if let Some(pending) = &pending {
            preview_area = Some(pending_area(pending, path, scroll_max, cx));
        } else if let Some(error) = &error {
            preview_area = Some(error_area(error, cx));
        } else if let Some(answer) = last_answer {
            preview_area = Some(last_answer_area(answer, path, scroll_max, cx));
        }

        let mut bar_children: Vec<AnyElement> = Vec::new();
        if let Some(message) = &store_error {
            bar_children.push(store_error_block(message, path, clear_confirm, cx));
            bar_children.push(divider_line(cx));
        } else if !configured {
            bar_children.push(setup_block(cx));
            bar_children.push(divider_line(cx));
        } else if !has_context {
            bar_children.push(
            div()
                .w_full()
                .px_3()
                .py_2()
                .child(
                    Label::new(tr!(
                        "Nothing to ask about yet. This meeting has no transcript, notes or summary."
                    ))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .line_height(rems(1.4)),
                )
                .into_any_element(),
        );
            bar_children.push(divider_line(cx));
        }
        if let Some(preview) = preview_area {
            bar_children.push(preview);
            bar_children.push(divider_line(cx));
        }

        let composer = self.chat_composer(cx, can_send, input_disabled, true);
        let mut content: Vec<AnyElement> = Vec::new();
        if history_open {
            let clear_disabled = busy || (!thread.has_messages() && store_error.is_none());
            let header = div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .w_full()
                .px_3()
                .py_2()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(IconName::Sparkles)
                                .size(px(14.))
                                .text_color(cx.theme().primary),
                        )
                        .child(
                            Label::new(tr!("Meeting chat"))
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("chat-clear")
                                .accessibility_id("chat-clear")
                                .ghost()
                                .compact()
                                .label(tr!("Clear chat"))
                                .disabled(clear_disabled)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.request_clear_chat(cx)),
                                ),
                        )
                        .child(
                            Button::new("chat-history-toggle")
                                .accessibility_id("chat-history-toggle")
                                .ghost()
                                .compact()
                                .icon(IconName::ChevronDown)
                                .label(tr!("Collapse"))
                                .aria_expanded(true)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.toggle_chat_history(cx)),
                                ),
                        ),
                );
            content.push(header.into_any_element());
            content.push(divider_line(cx));
            if clear_confirm {
                content.push(confirm_row(path, "chat-panel", cx));
            }
        }
        content.extend(bar_children);
        if history_open {
            let mut rows: Vec<AnyElement> = Vec::new();
            let show_empty_prompt = thread.messages.is_empty()
                && pending.is_none()
                && error.is_none()
                && store_error.is_none()
                && configured
                && has_context;
            if show_empty_prompt {
                rows.push(
                    Label::new(tr!(
                        "Ask anything about this meeting. Answers use its transcript, notes and summary."
                    ))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .line_height(rems(1.4))
                    .into_any_element(),
                );
            }
            for (index, message) in thread.messages.iter().enumerate() {
                match message.role {
                    chat_core::ChatRole::User => {
                        rows.push(user_bubble(message.content.clone(), cx));
                    }
                    chat_core::ChatRole::Assistant => {
                        rows.push(assistant_bubble(
                            format!("chat-md-{}-{index}", path.display()),
                            message.content.clone(),
                            false,
                            path,
                            cx,
                        ));
                    }
                }
            }
            if let Some(pending) = &pending {
                rows.push(user_bubble(pending.question.clone(), cx));
                if pending.answer.trim().is_empty() {
                    rows.push(thinking_row(cx));
                } else {
                    rows.push(assistant_bubble(
                        format!("chat-md-stream-{}", path.display()),
                        pending.answer.clone(),
                        true,
                        path,
                        cx,
                    ));
                }
            }
            if let Some(error) = &error {
                rows.push(user_bubble(error.question.clone(), cx));
                rows.push(error_row(error, cx));
            }
            let scroll = div()
                .relative()
                .w_full()
                .child(
                    div()
                        .id(format!("chat-history-scroll-{}", path.display()))
                        .w_full()
                        .max_h(scroll_max)
                        .overflow_y_scroll()
                        .track_scroll(&self.chat_history_scroll)
                        .child(div().v_flex().gap_3().w_full().px_3().py_3().children(rows)),
                )
                .vertical_scrollbar(&self.chat_history_scroll);
            content.push(scroll.into_any_element());
            content.push(divider_line(cx));
        } else if clear_confirm {
            content.push(confirm_row(path, "chat-panel", cx));
        }
        content.push(composer.into_any_element());

        let bar = div()
            .relative()
            .w_full()
            .v_flex()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted.opacity(0.28))
            .overflow_hidden()
            .children(content)
            .with_animation(
                format!(
                    "meeting-chat-card-{}-{}",
                    path.display(),
                    self.chat_anim_seq
                ),
                Animation::new(Duration::from_millis(160))
                    .with_easing(ease_out_cubic)
                    .with_max_fps(60.0),
                |el, delta| el.opacity(delta).top(px(6.0 * (1.0 - delta))),
            )
            .into_any_element();
        div()
            .w_full()
            .v_flex()
            .flex_shrink_0()
            .child(bar)
            .into_any_element()
    }

    fn chat_composer(
        &mut self,
        cx: &mut Context<Self>,
        can_send: bool,
        input_disabled: bool,
        show_minimize: bool,
    ) -> Div {
        let send = Button::new("chat-send")
            .accessibility_id("chat-send")
            .primary()
            .compact()
            .icon(IconName::Send)
            .label(tr!("Send"))
            .disabled(!can_send)
            .on_click(cx.listener(|this, _, window, cx| this.send_chat(window, cx)));
        let mut composer = div()
            .h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .px_3()
            .py_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .px_2()
                    .py_1()
                    .child(
                        Textarea::new(&self.chat_input)
                            .accessibility_id("chat-input")
                            .aria_label(tr!("Ask about this meeting"))
                            .appearance(false)
                            .bordered(false)
                            .disabled(input_disabled)
                            .w_full(),
                    ),
            )
            .child(send);
        if show_minimize {
            composer = composer.child(
                Button::new("chat-minimize")
                    .accessibility_id("chat-minimize")
                    .ghost()
                    .compact()
                    .icon(IconName::ChevronDown)
                    .accessibility_label(tr!("Minimize chat"))
                    .tooltip(tr!("Minimize chat"))
                    .on_click(cx.listener(|this, _, _, cx| this.minimize_chat(cx))),
            );
        }
        composer
    }
}

fn divider_line(cx: &mut Context<Tenca>) -> AnyElement {
    div()
        .w_full()
        .h(px(1.))
        .bg(cx.theme().border)
        .into_any_element()
}

fn answer_text_view(
    id: String,
    text: &str,
    path: &Path,
    stream_fade: bool,
    cx: &mut Context<Tenca>,
) -> AnyElement {
    let has_audio = session::audio_path(path).is_file();
    let display = if has_audio {
        chat_core::link_time_citations(text)
    } else {
        text.to_string()
    };
    let view = TextView::markdown(id.clone(), display)
        .selectable(true)
        .scrollable(false)
        .stream_fade(stream_fade)
        .text_sm()
        .line_height(rems(1.45))
        .w_full()
        .min_w_0();
    if !has_audio {
        return view.into_any_element();
    }

    let weak = cx.weak_entity();
    let seek_path = path.to_path_buf();
    let hovered = Arc::new(Mutex::new(None::<f64>));
    let hovered_hover = hovered.clone();
    let hovered_click = hovered.clone();
    let hovered_up = hovered.clone();
    let down_pos = Arc::new(Mutex::new(None::<Point<Pixels>>));
    let down_down = down_pos.clone();
    let down_up = down_pos.clone();
    let seek_path_click = seek_path.clone();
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
                let _ = weak_click.update(cx, |this, cx| {
                    this.seek_to_time(&seek_path_click, at, cx)
                });
            } else {
                cx.open_url(url.as_ref());
            }
        });
    div()
        .id(format!("chat-answer-wrap-{id}"))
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
                let _ = weak.update(cx, |this, cx| this.seek_to_time(&seek_path, at, cx));
            }
        })
        .child(view)
        .into_any_element()
}

fn last_answer_area(
    answer: String,
    path: &Path,
    max_height: Pixels,
    cx: &mut Context<Tenca>,
) -> AnyElement {
    let primary = cx.theme().primary;
    let muted = cx.theme().muted_foreground;
    div()
        .w_full()
        .h_flex()
        .items_start()
        .gap_2()
        .px_3()
        .py_2()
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
                .v_flex()
                .gap_1()
                .child(
                    Label::new(tr!("Last answer"))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted),
                )
                .child(
                    div()
                        .id("chat-last-answer-scroll")
                        .w_full()
                        .max_h(max_height)
                        .overflow_y_scrollbar()
                        .child(answer_text_view(
                            "chat-last-answer-md".to_string(),
                            &answer,
                            path,
                            false,
                            cx,
                        )),
                ),
        )
        .child(
            Button::new("chat-history-toggle")
                .accessibility_id("chat-history-toggle")
                .ghost()
                .compact()
                .flex_shrink_0()
                .icon(IconName::ChevronUp)
                .label(tr!("Expand"))
                .aria_expanded(false)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_chat_history(cx))),
        )
        .into_any_element()
}

fn pending_area(
    pending: &ChatPending,
    path: &Path,
    max_height: Pixels,
    cx: &mut Context<Tenca>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let mut area = div()
        .v_flex()
        .gap_2()
        .w_full()
        .px_3()
        .py_2()
        .child(
            Label::new(pending.question.clone())
                .text_sm()
                .line_height(rems(1.4))
                .w_full(),
        );
    if pending.answer.trim().is_empty() {
        area = area.child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .child(Spinner::new().icon(IconName::LoaderCircle).color(muted))
                .child(Label::new(tr!("Thinking…")).text_sm().text_color(muted)),
        );
    } else {
        area = area.child(
            div()
                .h_flex()
                .items_start()
                .gap_2()
                .w_full()
                .child(Spinner::new().icon(IconName::LoaderCircle).color(muted))
                .child(
                    div()
                        .id("chat-stream-preview-scroll")
                        .flex_1()
                        .min_w_0()
                        .max_h(max_height)
                        .overflow_y_scrollbar()
                        .child(answer_text_view(
                            "chat-stream-preview".to_string(),
                            &pending.answer,
                            path,
                            true,
                            cx,
                        )),
                ),
        );
    }
    area.into_any_element()
}

fn error_area(error: &ChatFailure, cx: &mut Context<Tenca>) -> AnyElement {
    let danger = cx.theme().danger;
    div()
        .v_flex()
        .gap_2()
        .w_full()
        .px_3()
        .py_2()
        .child(
            Label::new(error.question.clone())
                .text_sm()
                .line_height(rems(1.4))
                .w_full(),
        )
        .child(
            div()
                .h_flex()
                .items_start()
                .gap_2()
                .w_full()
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
                    Button::new("chat-retry")
                        .accessibility_id("chat-retry")
                        .ghost()
                        .compact()
                        .flex_shrink_0()
                        .icon(IconName::RotateCcw)
                        .label(tr!("Retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.retry_chat(cx))),
                ),
        )
        .into_any_element()
}

fn user_bubble(text: String, cx: &mut Context<Tenca>) -> AnyElement {
    div()
        .w_full()
        .h_flex()
        .justify_end()
        .child(
            div()
                .max_w(px(500.))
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

fn assistant_bubble(
    id: String,
    text: String,
    stream_fade: bool,
    path: &Path,
    cx: &mut Context<Tenca>,
) -> AnyElement {
    let primary = cx.theme().primary;
    div()
        .w_full()
        .h_flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_shrink_0()
                .size(px(24.))
                .rounded_md()
                .bg(primary.opacity(0.10))
                .h_flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Sparkles)
                        .size(px(14.))
                        .text_color(primary),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(answer_text_view(id, &text, path, stream_fade, cx)),
        )
        .into_any_element()
}

fn thinking_row(cx: &mut Context<Tenca>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .w_full()
        .h_flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_shrink_0()
                .size(px(24.))
                .rounded_md()
                .bg(cx.theme().primary.opacity(0.10))
                .h_flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Sparkles)
                        .size(px(14.))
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

fn error_row(error: &ChatFailure, cx: &mut Context<Tenca>) -> AnyElement {
    let danger = cx.theme().danger;
    div()
        .w_full()
        .h_flex()
        .items_start()
        .gap_3()
        .child(
            Icon::new(IconName::CircleAlert)
                .flex_shrink_0()
                .size(px(16.))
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
            Button::new("chat-retry")
                .accessibility_id("chat-retry")
                .ghost()
                .compact()
                .flex_shrink_0()
                .icon(IconName::RotateCcw)
                .label(tr!("Retry"))
                .on_click(cx.listener(|this, _, _, cx| this.retry_chat(cx))),
        )
        .into_any_element()
}

fn confirm_row(path: &Path, id_prefix: &str, cx: &mut Context<Tenca>) -> AnyElement {
    let path = path.to_path_buf();
    let danger = cx.theme().danger;
    div()
        .w_full()
        .h_flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .bg(danger.opacity(0.08))
        .child(Label::new(tr!("Clear this chat?")).text_sm().flex_1())
        .child(
            Button::new(format!("{id_prefix}-confirm"))
                .accessibility_id(format!("{id_prefix}-confirm"))
                .danger()
                .compact()
                .label(tr!("Clear chat"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.clear_chat(&path, window, cx)),
                ),
        )
        .child(
            Button::new(format!("{id_prefix}-cancel"))
                .accessibility_id(format!("{id_prefix}-cancel"))
                .ghost()
                .compact()
                .label(tr!("Cancel"))
                .on_click(cx.listener(|this, _, _, cx| this.cancel_clear_chat(cx))),
        )
        .into_any_element()
}

fn store_error_block(
    message: &str,
    path: &Path,
    confirm: bool,
    cx: &mut Context<Tenca>,
) -> AnyElement {
    let danger = cx.theme().danger;
    let mut block = div().v_flex().gap_2().w_full().px_3().py_2().child(
        div()
            .h_flex()
            .items_start()
            .gap_2()
            .w_full()
            .child(
                Icon::new(IconName::CircleAlert)
                    .flex_shrink_0()
                    .size(px(14.))
                    .text_color(danger),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Label::new(message.to_string())
                        .text_sm()
                        .text_color(danger)
                        .line_height(rems(1.4)),
                ),
            )
            .child(
                Button::new("chat-store-clear")
                    .accessibility_id("chat-store-clear")
                    .ghost()
                    .compact()
                    .flex_shrink_0()
                    .label(tr!("Clear chat"))
                    .on_click(cx.listener(|this, _, _, cx| this.request_clear_chat(cx))),
            ),
    );
    if confirm {
        block = block.child(confirm_row(path, "chat-store", cx));
    }
    block.into_any_element()
}

fn setup_block(cx: &mut Context<Tenca>) -> AnyElement {
    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .px_3()
        .py_2()
        .child(
            div().flex_1().min_w_0().child(
                Label::new(tr!(
                    "Set a summary endpoint and model in Settings to use chat."
                ))
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .line_height(rems(1.4)),
            ),
        )
        .child(
            Button::new("chat-open-settings")
                .accessibility_id("chat-open-settings")
                .outline()
                .compact()
                .flex_shrink_0()
                .label(tr!("Open Settings"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.route = Route::Settings;
                    this.settings_section = SettingsSection::Summary;
                    this.refresh_summary_models(cx);
                    cx.notify();
                })),
        )
        .into_any_element()
}
