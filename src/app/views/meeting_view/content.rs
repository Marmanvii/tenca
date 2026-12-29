use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use gpui::Animation;
use tenca::summary_doc::{self, Item, Section, SectionKind};
use tenca::tr;

impl Tenca {
    pub(crate) fn meeting_transcript_rows(
        &mut self,
        path: &Path,
        name: &str,
        lines: &[meeting::Line],
        has_audio: bool,
        active_line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Option<usize>) {
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut active_child: Option<usize> = None;
        let visible = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| speaker_matches(self.speaker, line.channel, line.speaker));
        let mut any = false;
        for (index, line) in visible {
            any = true;
            let focus = has_audio.then(|| {
                window
                    .use_keyed_state(format!("line-focus-{name}-{index}"), cx, |_, cx| {
                        cx.focus_handle()
                    })
                    .read(cx)
                    .clone()
            });
            let on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>> =
                has_audio.then(|| {
                    let seek_path = path.to_path_buf();
                    let seek_at = line.at;
                    Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.seek_to_time(&seek_path, seek_at, cx);
                    }))
                        as Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>
                });
            if active_line == Some(index) {
                active_child = Some(rows.len());
            }
            rows.push(
                line_row(
                    format!("saved-line-{index}"),
                    line.channel,
                    line.speaker,
                    line.at,
                    &line.text,
                    active_line == Some(index),
                    cx,
                    focus,
                    on_click,
                )
                .into_any_element(),
            );
        }
        if !any {
            let message = if lines.is_empty() {
                tr!("No transcript in this file.")
            } else {
                tr!("No lines for this speaker.")
            };
            rows.push(
                Label::new(message)
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .into_any_element(),
            );
        }
        (rows, active_child)
    }

    pub(crate) fn meeting_notes_rows(
        &mut self,
        path: &Path,
        notes: &[Note],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows: Vec<AnyElement> = Vec::new();
        let collapsing = self
            .note_collapse
            .as_ref()
            .filter(|collapse| !collapse.live && collapse.path.as_path() == path)
            .map(|collapse| collapse.index);
        if notes.is_empty() {
            rows.push(
                Label::new(tr!("No notes yet"))
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .into_any_element(),
            );
        }
        for (index, note) in notes.iter().enumerate() {
            if self.editing_note == Some(index) && !self.editing_note_live {
                let edit_input = self
                    .note_edit
                    .as_ref()
                    .map(|input| Textarea::new(input).aria_label(tr!("Note text")).w_full());
                let save_path = path.to_path_buf();
                rows.push(
                    div()
                        .id(format!("edit-note-{index}"))
                        .h_flex()
                        .items_start()
                        .gap_3()
                        .w_full()
                        .py(px(6.))
                        .child(
                            Label::new(clock(note.at))
                                .text_xs()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(div().flex_1().min_w_0().children(edit_input))
                        .child(
                            Button::new(format!("note-save-{index}"))
                                .accessibility_id(format!("note-save-{index}"))
                                .primary()
                                .compact()
                                .icon(IconName::Check)
                                .label(tr!("Save note"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.save_note(&save_path, index, cx)
                                })),
                        )
                        .child(
                            Button::new(format!("note-cancel-{index}"))
                                .accessibility_id(format!("note-cancel-{index}"))
                                .ghost()
                                .compact()
                                .icon(IconName::X)
                                .label(tr!("Cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_note_edit();
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                );
            } else {
                let row = div().w_full().child(saved_note_row(
                    format!("saved-note-{index}"),
                    index,
                    note,
                    path,
                    cx,
                ));
                if collapsing == Some(index) {
                    rows.push(
                        row.with_animation(
                            format!("saved-note-collapse-{index}"),
                            Animation::new(Duration::from_millis(160))
                                .with_easing(ease_out_cubic)
                                .with_max_fps(60.0),
                            |row, delta| row.opacity(1.0 - delta),
                        )
                        .into_any_element(),
                    );
                } else {
                    rows.push(row.into_any_element());
                }
            }
        }
        rows
    }

    pub(crate) fn meeting_summary_header(
        &self,
        path: &Path,
        summary: &Option<meeting::Summary>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let entry = summary
            .as_ref()
            .filter(|entry| !entry.markdown.trim().is_empty())?;
        let generating = self.summary_target.as_deref() == Some(path);
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let model = entry
            .model
            .as_deref()
            .map(summarize::model_display)
            .filter(|label| !label.is_empty());
        let mut title_block = div()
            .v_flex()
            .gap_1()
            .min_w_0()
            .flex_shrink_0()
            .child(
                Label::new(tr!("Meeting summary"))
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD),
            );
        if let Some(model) = model {
            title_block = title_block.child(
                Label::new(tr!("Generated by {model}", model = model))
                    .text_xs()
                    .text_color(muted),
            );
        }
        let copied_summary = self.copied_active(Copied::Summary, path);
        let copy_label = if copied_summary {
            tr!("Copied summary")
        } else {
            tr!("Copy summary")
        };
        let copy = Button::new("copy-summary")
            .accessibility_id("copy-summary")
            .ghost()
            .compact()
            .icon(if copied_summary {
                IconName::Check
            } else {
                IconName::Copy
            })
            .accessibility_label(copy_label.clone())
            .tooltip(copy_label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.copy_export(ExportKind::Summary, cx)
            }));
        let save_path = path.to_path_buf();
        let save_label = ExportKind::Summary.save_label().to_string();
        let save = Button::new("save-summary")
            .accessibility_id("save-summary")
            .ghost()
            .compact()
            .icon(IconName::FileDown)
            .accessibility_label(save_label.clone())
            .tooltip(save_label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.save_export(&save_path, ExportKind::Summary, cx)
            }));
        let generate_path = path.to_path_buf();
        let regenerate = Button::new("regenerate-summary")
            .accessibility_id("regenerate-summary")
            .outline()
            .compact()
            .flex_shrink_0()
            .icon(IconName::RotateCcw)
            .loading(generating)
            .loading_icon(IconName::LoaderCircle)
            .disabled(generating)
            .label(tr!("Regenerate"))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.generate_summary(generate_path.clone(), cx)
            }));
        Some(
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .w_full()
                .px(px(16.))
                .py(px(12.))
                .border_b_1()
                .border_color(border)
                .flex_wrap()
                .child(title_block)
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(self.summary_preset_button(cx))
                        .child(self.summary_language_button(path, cx))
                        .child(copy)
                        .child(save)
                        .child(regenerate),
                ),
        )
    }

    pub(crate) fn meeting_summary_rows(
        &mut self,
        path: &Path,
        summary: &Option<meeting::Summary>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut rows: Vec<AnyElement> = Vec::new();
        let generating = self.summary_target.as_deref() == Some(path);
        let error = self
            .summary_error
            .as_ref()
            .filter(|(at, _)| at == path)
            .map(|(_, message)| message.clone());
        match &summary {
            Some(entry) if !entry.markdown.trim().is_empty() => {
                let doc = summary_doc::parse(&entry.markdown);
                if doc.sections.is_empty() {
                    rows.push(
                        TextView::markdown("summary-markdown", entry.markdown.clone())
                            .selectable(true)
                            .scrollable(false)
                            .text_base()
                            .line_height(rems(1.45))
                            .w_full()
                            .min_w_0()
                            .into_any_element(),
                    );
                } else {
                    for (index, section) in doc.sections.iter().enumerate() {
                        rows.push(summary_section(section, index == 0, cx));
                    }
                }
                if let Some(message) = error {
                    rows.push(summary_error_row(message, cx));
                }
            }
            _ => {
                if generating {
                    rows.push(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .w_full()
                            .pt(px(4.))
                            .child(
                                Spinner::new()
                                    .icon(IconName::LoaderCircle)
                                    .color(cx.theme().muted_foreground),
                            )
                            .child(
                                Label::new(tr!("Generating summary…"))
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .into_any_element(),
                    );
                } else {
                    rows.push(self.summary_empty_state(path, cx));
                }
                if let Some(message) = error {
                    rows.push(summary_error_row(message, cx));
                }
            }
        }
        rows
    }

    fn summary_empty_state(&mut self, path: &Path, cx: &mut Context<Self>) -> AnyElement {
        let generate_path = path.to_path_buf();
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let model = self.config.summary.model.trim();
        let note = if model.is_empty() {
            tr!("Uses the model set in Settings.")
        } else {
            let label = summarize::model_display(model);
            tr!("Uses {model} from Settings", model = label)
        };
        div()
            .v_flex()
            .items_center()
            .justify_center()
            .gap_3()
            .flex_1()
            .w_full()
            .px(px(20.))
            .py(px(36.))
            .child(
                div()
                    .size(px(46.))
                    .rounded(px(12.))
                    .bg(cx.theme().accent)
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Sparkles)
                            .size(px(22.))
                            .text_color(cx.theme().accent_foreground),
                    ),
            )
            .child(
                Label::new(tr!("No summary yet"))
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                div().max_w(px(340.)).child(
                    Label::new(tr!(
                        "Turn this transcript into a short brief with decisions, action items and follow-ups."
                    ))
                    .text_sm()
                    .text_color(muted)
                    .line_height(rems(1.5))
                    .whitespace_normal(),
                ),
            )
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        div()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(border)
                            .child(self.summary_preset_button(cx)),
                    )
                    .child(
                        div()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(border)
                            .child(self.summary_language_button(path, cx)),
                    ),
            )
            .child(
                Button::new("generate-summary")
                    .accessibility_id("generate-summary")
                    .primary()
                    .icon(IconName::Sparkles)
                    .label(tr!("Generate summary"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.generate_summary(generate_path.clone(), cx)
                    })),
            )
            .child(
                Label::new(note)
                    .text_xs()
                    .text_color(muted),
            )
            .into_any_element()
    }
}

fn summary_error_row(message: String, cx: &mut Context<Tenca>) -> AnyElement {
    Label::new(message)
        .text_sm()
        .text_color(cx.theme().danger)
        .whitespace_normal()
        .into_any_element()
}

fn summary_section(section: &Section, first: bool, cx: &mut Context<Tenca>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let mut wrapper = div().v_flex().gap_2().w_full();
    if !first {
        wrapper = wrapper
            .pt(px(12.))
            .border_t_1()
            .border_color(cx.theme().border);
    }
    if !section.title.is_empty() {
        let mut head = div()
            .h_flex()
            .items_center()
            .gap_2()
            .w_full()
            .child(
                Label::new(section.title.to_uppercase())
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted),
            );
        if !section.items.is_empty() {
            head = head.child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded_full()
                    .bg(cx.theme().muted)
                    .child(
                        Label::new(section.items.len().to_string())
                            .text_xs()
                            .text_color(muted),
                    ),
            );
        }
        wrapper = wrapper.child(head);
    }
    for paragraph in &section.paragraphs {
        wrapper = wrapper.child(
            Label::new(paragraph.clone())
                .selectable(true)
                .text_base()
                .line_height(rems(1.55))
                .whitespace_normal(),
        );
    }
    if !section.items.is_empty() {
        let mut list = div().v_flex().gap(px(7.)).w_full();
        for item in &section.items {
            list = list.child(summary_item_row(section.kind, item, cx));
        }
        wrapper = wrapper.child(list);
    }
    wrapper.into_any_element()
}

fn summary_item_row(kind: SectionKind, item: &Item, cx: &mut Context<Tenca>) -> AnyElement {
    match item {
        Item::Task { text, checked } => summary_task_row(*checked, text, cx),
        Item::Bullet(text) => match kind {
            SectionKind::ActionItems => summary_task_row(false, text, cx),
            SectionKind::Decisions => div()
                .h_flex()
                .items_start()
                .gap_2()
                .w_full()
                .child(
                    Icon::new(IconName::Check)
                        .size(px(13.))
                        .flex_shrink_0()
                        .text_color(cx.theme().primary)
                        .mt(px(2.)),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(text.clone())
                            .selectable(true)
                            .text_sm()
                            .line_height(rems(1.5))
                            .whitespace_normal(),
                    ),
                )
                .into_any_element(),
            _ => div()
                .h_flex()
                .items_start()
                .gap_2()
                .w_full()
                .child(
                    div()
                        .size(px(4.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(cx.theme().muted_foreground)
                        .mt(px(7.)),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Label::new(text.clone())
                            .selectable(true)
                            .text_sm()
                            .line_height(rems(1.5))
                            .whitespace_normal(),
                    ),
                )
                .into_any_element(),
        },
    }
}

fn summary_task_row(checked: bool, text: &str, cx: &mut Context<Tenca>) -> AnyElement {
    let mut checkbox = div()
        .size(px(15.))
        .flex_shrink_0()
        .rounded(px(4.))
        .border_1()
        .border_color(cx.theme().border)
        .mt(px(2.))
        .h_flex()
        .items_center()
        .justify_center();
    if checked {
        checkbox = checkbox
            .bg(cx.theme().primary)
            .border_color(cx.theme().primary)
            .child(
                Icon::new(IconName::Check)
                    .size(px(11.))
                    .text_color(cx.theme().background),
            );
    }
    div()
        .h_flex()
        .items_start()
        .gap_2()
        .w_full()
        .child(checkbox)
        .child(
            div().flex_1().min_w_0().child(
                Label::new(text.to_string())
                    .selectable(true)
                    .text_sm()
                    .line_height(rems(1.5))
                    .whitespace_normal(),
            ),
        )
        .into_any_element()
}
