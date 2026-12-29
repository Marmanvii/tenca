use crate::app::assets::{PROVIDER_OLLAMA_ASSET, PROVIDER_OPENROUTER_ASSET};
use crate::app::prelude::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn settings_summary(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let summary_surface = settings_surface(cx)
            .child(settings_group_heading(
                tr!("Connection"),
                tr!("Used for summaries and meeting chat. Pick a preset or enter any OpenAI-compatible chat endpoint."),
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
                                Label::new(tr!("Quick setup"))
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                Label::new(tr!(
                                    "Fill the endpoint and model for a known provider."
                                ))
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
                                outline_button("preset-openrouter")
                                    .accessibility_id("preset-openrouter")
                                    .accessibility_label("OpenRouter")
                                    .tooltip("OpenRouter")
                                    .child(
                                        svg()
                                            .path(PROVIDER_OPENROUTER_ASSET)
                                            .size(px(18.))
                                            .text_color(cx.theme().foreground),
                                    )
                                    .child(Label::new("OpenRouter").text_sm())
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
                                outline_button("preset-ollama")
                                    .accessibility_id("preset-ollama")
                                    .accessibility_label("Ollama")
                                    .tooltip("Ollama")
                                    .child(
                                        svg()
                                            .path(PROVIDER_OLLAMA_ASSET)
                                            .size(px(18.))
                                            .text_color(cx.theme().foreground),
                                    )
                                    .child(Label::new("Ollama").text_sm())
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
                tr!("Endpoint"),
                None,
                Input::new(&self.summary_endpoint).aria_label(tr!("Summary endpoint")),
                cx,
            ))
            .child(field_block(
                tr!("Model"),
                None,
                Input::new(&self.summary_model)
                    .list(&self.summary_model_list)
                    .aria_label(tr!("Summary model")),
                cx,
            ))
            .child(field_block(
                tr!("API key"),
                None,
                Input::new(&self.summary_key)
                    .mask_toggle()
                    .aria_label(tr!("Summary API key")),
                cx,
            ))
            .child(
                Label::new(tr!("Saved as you type. The key is kept in config.json."))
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
                let name = summarize::preset_display_name(preset);
                let instructions = summarize::preset_display_instructions(preset);
                let mut row = div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if selected { primary } else { border_color })
                    .bg(if selected {
                        primary.opacity(0.10)
                    } else {
                        cx.theme().popover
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
                            .accessibility_label(tr!(
                                "Use {name}",
                                name = summarize::preset_choice_name(preset)
                            ))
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
                                                div().flex_1().min_w_0().child(
                                                    Label::new(name)
                                                        .text_sm()
                                                        .font_weight(if selected {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::MEDIUM
                                                        })
                                                        .whitespace_normal(),
                                                ),
                                            )
                                            .children(custom_index.is_some().then(|| {
                                                Label::new(tr!("Custom"))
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
                                            .line_height(rems(1.35))
                                            .text_color(muted)
                                            .w_full()
                                            .whitespace_normal(),
                                    ),
                            ),
                    );
                if let Some(index) = custom_index {
                    row = row
                        .child(
                            ghost_button(format!("summary-preset-edit-{index}"))
                                .icon(IconName::Pencil)
                                .accessibility_label(tr!("Edit preset"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_summary_preset_editor(Some(index), window, cx)
                                })),
                        )
                        .child(
                            Button::new(format!("summary-preset-delete-{index}"))
                                .custom(danger_ghost(cx))
                                .compact()
                                .icon(IconName::Trash)
                                .accessibility_label(tr!("Delete preset"))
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
            let error = draft.error;
            div()
                .v_flex()
                .gap_3()
                .w_full()
                .rounded(px(12.))
                .border_1()
                .border_color(border_color)
                .bg(background)
                .p_3()
                .child(
                    Label::new(if index.is_some() {
                        tr!("Edit preset")
                    } else {
                        tr!("New preset")
                    })
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD),
                )
                .child(field_block(
                    tr!("Name"),
                    None,
                    Input::new(&name).aria_label(tr!("Summary preset name")),
                    cx,
                ))
                .child(field_block(
                    tr!("Instructions"),
                    Some(&tr!("Shapes the summary style. Transcript, notes and language rules still apply.")),
                    Textarea::new(&instructions)
                        .aria_label(tr!("Summary preset instructions"))
                        .w_full(),
                    cx,
                ))
                .children(error.map(|error| {
                    Label::new(error.message())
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
                                    tr!("Save changes")
                                } else {
                                    tr!("Create preset")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_summary_preset_editor(cx)
                                })),
                        )
                        .child(
                            ghost_button("summary-preset-cancel")
                                .label(tr!("Cancel"))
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
                tr!("Summary preset"),
                tr!("Choose how summaries are written, or create a custom style."),
                cx,
            ))
            .child(div().v_flex().gap_2().w_full().children(preset_rows))
            .children(preset_editor);
        if self.summary_preset_draft.is_none() {
            presets_surface = presets_surface.child(
                outline_button("summary-preset-new")
                    .rounded(px(12.))
                    .icon(IconName::Plus)
                    .label(tr!("New preset"))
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
                            Label::new(tr!("Summarize when a recording stops"))
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(
                            Label::new(tr!("Creates a summary automatically after each meeting."))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
                .child(
                    Switch::new("auto-summary")
                        .checked(self.config.summary.auto)
                        .accessibility_label(tr!("Summarize when a recording stops"))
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
