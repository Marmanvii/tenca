use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;
use gpui::Animation;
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
                    .use_keyed_state(
                        format!("line-focus-{name}-{index}"),
                        cx,
                        |_, cx| cx.focus_handle(),
                    )
                    .read(cx)
                    .clone()
            });
            let on_click: Option<
                Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
            > = has_audio.then(|| {
                let seek_path = path.to_path_buf();
                let seek_at = line.at;
                Box::new(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.seek_to_time(&seek_path, seek_at, cx);
                })) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>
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
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.save_note(&save_path, index, cx)
                                    },
                                )),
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
                let generate_path = path.to_path_buf();
                let mut bar = toolbar(cx).flex_wrap();
                if let Some(model) = entry
                    .model
                    .as_deref()
                    .map(summarize::model_display)
                    .filter(|label| !label.is_empty())
                {
                    bar = bar.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Icon::new(IconName::FileText)
                                    .flex_shrink_0()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                Label::new(tr!("Generated by {model}", model = model))
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate(),
                            ),
                    );
                } else {
                    bar = bar.child(div().flex_1());
                }
                let summary_path = path.to_path_buf();
                let copied_summary = self.copied_active(Copied::Summary, path);
                bar = bar
                    .child(self.summary_language_button(path, cx))
                    .child(self.summary_preset_button(cx))
                    .child(
                        Button::new("copy-summary")
                            .accessibility_id("copy-summary")
                            .ghost()
                            .compact()
                            .flex_shrink_0()
                            .icon(if copied_summary {
                                IconName::Check
                            } else {
                                IconName::Copy
                            })
                            .label(tr!("Copy summary"))
                            .accessibility_label(if copied_summary {
                                tr!("Copied summary")
                            } else {
                                tr!("Copy summary")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_export(ExportKind::Summary, cx)
                            })),
                    )
                    .child(
                        Button::new("save-summary")
                            .accessibility_id("save-summary")
                            .outline()
                            .compact()
                            .flex_shrink_0()
                            .icon(IconName::FileDown)
                            .label(ExportKind::Summary.save_label())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.save_export(&summary_path, ExportKind::Summary, cx)
                            })),
                    )
                    .child(
                        Button::new("regenerate-summary")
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
                            })),
                    );
                rows.push(bar.into_any_element());
                if let Some(message) = error {
                    rows.push(
                        Label::new(message)
                            .text_sm()
                            .text_color(cx.theme().danger)
                            .into_any_element(),
                    );
                }
                rows.push(
                    TextView::markdown("summary-markdown", entry.markdown.clone())
                        .selectable(true)
                        .scrollable(false)
                        .text_base()
                        .line_height(rems(1.45))
                        .w_full()
                        .min_w_0()
                        .pt(px(4.))
                        .into_any_element(),
                );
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
                    let generate_path = path.to_path_buf();
                    rows.push(
                        div()
                            .v_flex()
                            .items_start()
                            .gap_3()
                            .w_full()
                            .pt(px(4.))
                            .child(
                                Label::new(tr!("No summary yet"))
                                    .text_base()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new(tr!("Uses the model set in Settings."))
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(
                                Button::new("generate-summary")
                                    .accessibility_id("generate-summary")
                                    .primary()
                                    .icon(IconName::FileText)
                                    .label(tr!("Generate summary"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.generate_summary(generate_path.clone(), cx)
                                    })),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(self.summary_preset_button(cx))
                                    .child(self.summary_language_button(path, cx)),
                            )
                            .into_any_element(),
                    );
                }
                if let Some(message) = error {
                    rows.push(
                        Label::new(message)
                            .text_sm()
                            .text_color(cx.theme().danger)
                            .into_any_element(),
                    );
                }
            }
        }
        rows
    }
}
