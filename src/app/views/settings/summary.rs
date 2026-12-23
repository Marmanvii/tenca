use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;

impl Tenca {
    pub(crate) fn settings_summary(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let summary_surface = settings_surface(cx)
            .child(settings_group_heading(
                "Connection",
                "Pick a preset or enter any OpenAI-compatible chat endpoint.",
                cx,
            ))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .w_full()
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Label::new("Quick setup")
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new("Fill the endpoint and model for a known provider.")
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .flex_shrink_0()
                            .child(
                                Button::new("preset-openrouter")
                                    .outline()
                                    .compact()
                                    .label("OpenRouter")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_summary_preset(
                                            "https://openrouter.ai/api/v1",
                                            "openai/gpt-4o-mini",
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                Button::new("preset-ollama")
                                    .outline()
                                    .compact()
                                    .label("Ollama")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_summary_preset(
                                            "http://127.0.0.1:11434/v1",
                                            "llama3.2",
                                            window,
                                            cx,
                                        )
                                    })),
                            ),
                    ),
            )
            .child(field_block(
                "Endpoint",
                None,
                Input::new(&self.summary_endpoint).aria_label("Summary endpoint"),
                cx,
            ))
            .child(field_block(
                "Model",
                None,
                Input::new(&self.summary_model).aria_label("Summary model"),
                cx,
            ))
            .child(field_block(
                "API key",
                None,
                Input::new(&self.summary_key)
                    .mask_toggle()
                    .aria_label("Summary API key"),
                cx,
            ))
            .child(
                Label::new("Saved as you type. The key is kept in config.json.")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            );
        let active_preset = summarize::active_preset(&self.config.summary);
        let preset_items = summarize::presets(&self.config.summary);
        let primary = cx.theme().primary;
        let border_color = cx.theme().border;
        let muted = cx.theme().muted_foreground;
        let background = cx.theme().background;
        let preset_rows = preset_items
            .iter()
            .map(|preset| {
                let selected = preset.id == active_preset.id;
                let custom_index = self
                    .config
                    .summary
                    .presets
                    .iter()
                    .position(|candidate| candidate.id == preset.id);
                let preset_id = preset.id.clone();
                let name = preset.name.clone();
                let instructions = preset.instructions.clone();
                let mut row = div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(if selected { primary } else { border_color })
                    .bg(if selected {
                        primary.opacity(0.07)
                    } else {
                        background
                    })
                    .p_2()
                    .child(
                        Button::new(format!("summary-preset-{}", preset.id))
                            .ghost()
                            .flex_1()
                            .min_w_0()
                            .h_auto()
                            .min_h(px(52.))
                            .px_2()
                            .py_1()
                            .selected(selected)
                            .toggled(selected)
                            .accessibility_label(format!("Use {}", preset.name))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_summary_preset(&preset_id, cx);
                            }))
                            .child(
                                div()
                                    .v_flex()
                                    .items_start()
                                    .gap(px(2.))
                                    .w_full()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .w_full()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        Label::new(name)
                                                            .text_sm()
                                                            .font_weight(if selected {
                                                                FontWeight::SEMIBOLD
                                                            } else {
                                                                FontWeight::MEDIUM
                                                            })
                                                            .truncate(),
                                                    ),
                                            )
                                            .children(custom_index.is_some().then(|| {
                                                Label::new("Custom")
                                                    .flex_shrink_0()
                                                    .text_xs()
                                                    .text_color(muted)
                                            }))
                                            .children(selected.then(|| {
                                                Icon::new(IconName::Check)
                                                    .flex_shrink_0()
                                                    .size(px(14.))
                                                    .text_color(primary)
                                            })),
                                    )
                                    .child(
                                        Label::new(instructions)
                                            .text_xs()
                                            .text_color(muted)
                                            .w_full()
                                            .truncate(),
                                    ),
                            ),
                    );
                if let Some(index) = custom_index {
                    row = row
                        .child(
                            Button::new(format!("summary-preset-edit-{index}"))
                                .ghost()
                                .compact()
                                .icon(IconName::Pencil)
                                .accessibility_label("Edit preset")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_summary_preset_editor(Some(index), window, cx)
                                })),
                        )
                        .child(
                            Button::new(format!("summary-preset-delete-{index}"))
                                .custom(danger_ghost(cx))
                                .compact()
                                .icon(IconName::Trash)
                                .accessibility_label("Delete preset")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.delete_summary_preset(index, cx)
                                })),
                        );
                }
                row.into_any_element()
            })
            .collect::<Vec<_>>();
        let preset_editor = self.summary_preset_draft.as_ref().map(|draft| {
            let index = draft.index;
            let name = draft.name.clone();
            let instructions = draft.instructions.clone();
            let error = draft.error.clone();
            div()
                .v_flex()
                .gap_3()
                .w_full()
                .rounded_lg()
                .border_1()
                .border_color(border_color)
                .bg(background)
                .p_3()
                .child(
                    Label::new(if index.is_some() {
                        "Edit preset"
                    } else {
                        "New preset"
                    })
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .child(field_block(
                    "Name",
                    None,
                    Input::new(&name).aria_label("Summary preset name"),
                    cx,
                ))
                .child(field_block(
                    "Instructions",
                    Some("Shapes the summary style. Transcript, notes and language rules still apply."),
                    Textarea::new(&instructions)
                        .aria_label("Summary preset instructions")
                        .w_full(),
                    cx,
                ))
                .children(error.map(|message| {
                    Label::new(message)
                        .text_sm()
                        .text_color(cx.theme().danger)
                }))
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .child(
                            Button::new("summary-preset-save")
                                .primary()
                                .compact()
                                .label(if index.is_some() {
                                    "Save changes"
                                } else {
                                    "Create preset"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_summary_preset_editor(cx)
                                })),
                        )
                        .child(
                            Button::new("summary-preset-cancel")
                                .ghost()
                                .compact()
                                .label("Cancel")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.summary_preset_draft = None;
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element()
        });
        let mut presets_surface = settings_surface(cx)
            .child(settings_group_heading(
                "Summary preset",
                "Choose how summaries are written, or create a custom style.",
                cx,
            ))
            .child(div().v_flex().gap_2().w_full().children(preset_rows))
            .children(preset_editor);
        if self.summary_preset_draft.is_none() {
            presets_surface = presets_surface.child(
                Button::new("summary-preset-new")
                    .outline()
                    .compact()
                    .icon(IconName::Plus)
                    .label("New preset")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_summary_preset_editor(None, window, cx)
                    })),
            );
        }
        let automation = settings_surface(cx).child(
            div()
                .h_flex()
                .items_center()
                .gap_4()
                .w_full()
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new("Summarize when a recording stops")
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(
                            Label::new("Creates a summary automatically after each meeting.")
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    Switch::new("auto-summary")
                        .checked(self.config.summary.auto)
                        .accessibility_label("Summarize when a recording stops")
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.config.summary.auto = *checked;
                            this.config.save();
                            cx.notify();
                        })),
                ),
        );
        div()
            .v_flex()
            .gap_5()
            .w_full()
            .child(summary_surface)
            .child(presets_surface)
            .child(automation)
            .into_any_element()
    }
}
