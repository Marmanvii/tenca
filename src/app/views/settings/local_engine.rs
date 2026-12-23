use crate::app::prelude::*;
use crate::app::*;
use crate::app::util::*;
use crate::app::views::*;

impl Tenca {
    pub(crate) fn settings_local_engine(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let local_mode = self.local_mode();
        if !local_mode {
            return None;
        }
        let engine_status = self.engine_status.clone();
        let download_speeds: HashMap<String, f64> = self
            .download_rates
            .iter()
            .map(|(model, rate)| (model.clone(), rate.speed))
            .collect();
        let selected_model = self.engine_model.read(cx).value().trim().to_string();
        let normalized_model = tenca::engine::normalize_model(&selected_model);
        let typed_blocked = self
            .engine_models
            .iter()
            .find(|model| model.id == normalized_model)
            .is_some_and(|model| {
                !self.model_cache.get(&model.id).copied().unwrap_or(false)
            });
        let apply_disabled = self.engine_applying
            || self.checking
            || self.handle.is_some()
            || selected_model.is_empty()
            || typed_blocked;

            if engine_status.managed {
                let (status_text, status_color) = match &engine_status.state {
                    EngineState::Error => (
                        engine_status
                            .error
                            .clone()
                            .unwrap_or_else(|| "Local engine error".to_string()),
                        cx.theme().danger,
                    ),
                    EngineState::Starting => (
                        format!("Starting: {}", engine_status.phase),
                        cx.theme().muted_foreground,
                    ),
                    EngineState::Running => {
                        let origin = if engine_status.owned {
                            ""
                        } else {
                            " · already running"
                        };
                        let text = if engine_status.loaded {
                            format!("Running: {} loaded{origin}", engine_status.model)
                        } else {
                            format!(
                                "Running: {} (weights released){origin}",
                                engine_status.model
                            )
                        };
                        (text, cx.theme().foreground)
                    }
                    EngineState::Stopped => (
                        "Not running. Start a meeting to start it.".to_string(),
                        cx.theme().muted_foreground,
                    ),
                    EngineState::Remote => (String::new(), cx.theme().muted_foreground),
                };
                let status_icon = match &engine_status.state {
                    EngineState::Error => IconName::CircleAlert,
                    EngineState::Starting => IconName::LoaderCircle,
                    EngineState::Running => IconName::CircleCheck,
                    EngineState::Stopped | EngineState::Remote => IconName::Info,
                };
                let action = if engine_status.running {
                    "Apply & restart"
                } else {
                    "Save & start"
                };

                let status_panel = div()
                    .v_flex()
                    .gap_2()
                    .w_full()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .w_full()
                            .child(
                                Icon::new(status_icon).text_color(status_color),
                            )
                            .child(
                                Label::new(status_text)
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(status_color),
                            ),
                    )
                    .children(engine_status.download.as_ref().map(|download| {
                        let speed = download_speeds
                            .get(&engine_status.configured_model)
                            .copied()
                            .unwrap_or(0.0);
                        div()
                            .v_flex()
                            .gap_2()
                            .w_full()
                            .child(
                                Label::new(format!(
                                    "Downloading model · {}",
                                    download_status(download, speed, true)
                                ))
                                .text_xs()
                                .text_color(cx.theme().muted_foreground),
                            )
                            .child(progress_bar(
                                "engine-download-progress",
                                "Model download progress",
                                download.fraction(),
                                download.total == 0,
                                cx,
                            ))
                    }))
                    .child(
                        Label::new(format!(
                            "Shared with STT Bridge · {}",
                            engine_status.data_dir.display()
                        ))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground),
                    );

                let model_list = div()
                    .v_flex()
                    .w_full()
                    .children(self.engine_models.iter().enumerate().map(
                        |(index, model)| {
                            let cached =
                                self.model_cache.get(&model.id).copied().unwrap_or(false);
                            let selected = cached && normalized_model == model.id;
                            let display = if model.label.is_empty() {
                                model.id.clone()
                            } else {
                                model.label.clone()
                            };
                            let id = model.id.clone();
                            let tags = model.tags.join(" · ");
                            let details = if tags.is_empty() {
                                id.clone()
                            } else {
                                format!("{id} · {tags}")
                            };
                            let size = model.size.clone();
                            let row_download = self.model_downloads.get(&id).cloned().or_else(
                                || {
                                    if engine_status.configured_model == id
                                        && engine_status.download.is_some()
                                    {
                                        engine_status.download.clone()
                                    } else {
                                        None
                                    }
                                },
                            );
                            let row_speed =
                                download_speeds.get(&id).copied().unwrap_or(0.0);
                            let in_use = (engine_status.running
                                && engine_status.model == id)
                                || (engine_status.configured_model == id
                                    && matches!(
                                        engine_status.state,
                                        EngineState::Starting
                                    ));
                            let busy = self.engine_applying || self.checking;
                            let show_download = !cached && row_download.is_none();
                            let delete_disabled =
                                !cached || row_download.is_some() || in_use || busy;
                            let row_id = id.clone();
                            let selectable = cached;
                            let download_id = id.clone();
                            let download_label_for_click = display.clone();
                            let download_accessibility =
                                format!("Download progress for {id}");
                            let delete_id = id.clone();
                            let delete_label_for_click = display.clone();
                            let title_color = if cached {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            };
                            let hover_bg = cx.theme().muted.opacity(0.55);
                            let indicator_border = if selected {
                                cx.theme().primary
                            } else if cached {
                                cx.theme().muted_foreground.opacity(0.55)
                            } else {
                                cx.theme().border
                            };
                            let mut row = div()
                                .id(format!("engine-model-{index}"))
                                .accessibility_id(format!("engine-model-{index}"))
                                .role(gpui::Role::RadioButton)
                                .aria_selected(selected)
                                .aria_label(display.clone())
                                .h_flex()
                                .items_center()
                                .gap_3()
                                .w_full()
                                .px_3()
                                .py_3()
                                .bg(if selected {
                                    cx.theme().primary.opacity(0.08)
                                } else if cached {
                                    cx.theme().background
                                } else {
                                    cx.theme().background.opacity(0.0)
                                });
                            if index > 0 {
                                row = row.border_t_1().border_color(cx.theme().border);
                            }
                            if cached && !selected {
                                row = row
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(hover_bg));
                            }
                            row.on_click(cx.listener(move |this, _, window, cx| {
                                if !selectable {
                                    return;
                                }
                                let row_id = row_id.clone();
                                this.engine_model.update(cx, |state, cx| {
                                    state.set_value(row_id, window, cx);
                                });
                                this.notice = None;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(16.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .border_1()
                                    .border_color(indicator_border)
                                    .children(selected.then(|| {
                                        div()
                                            .size(px(8.))
                                            .rounded_full()
                                            .bg(cx.theme().primary)
                                    })),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .gap_1()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        Label::new(display)
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(title_color),
                                    )
                                    .child(
                                        Label::new(details)
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .children(row_download.as_ref().map(|download| {
                                        div()
                                            .v_flex()
                                            .gap_1()
                                            .w_full()
                                            .mt(px(2.))
                                            .child(
                                                Label::new(format!(
                                                    "Downloading · {}",
                                                    download_status(
                                                        download,
                                                        row_speed,
                                                        true
                                                    )
                                                ))
                                                .text_xs()
                                                .text_color(
                                                    cx.theme().muted_foreground,
                                                ),
                                            )
                                            .child(progress_bar(
                                                format!("model-download-progress-{index}"),
                                                download_accessibility.clone(),
                                                download.fraction(),
                                                download.total == 0,
                                                cx,
                                            ))
                                    })),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_shrink_0()
                                    .child(
                                        Label::new(size)
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground),
                                    )
                                    .children(cached.then(|| {
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                Icon::new(IconName::Check)
                                                    .size(px(14.))
                                                    .text_color(
                                                        cx.theme().muted_foreground,
                                                    ),
                                            )
                                            .child(
                                                Label::new("Downloaded")
                                                    .text_xs()
                                                    .text_color(
                                                        cx.theme().muted_foreground,
                                                    ),
                                            )
                                    }))
                                    .children(show_download.then(|| {
                                        let download_id = download_id.clone();
                                        let label = download_label_for_click.clone();
                                        Button::new(format!("engine-download-{index}"))
                                            .outline()
                                            .compact()
                                            .label("Download")
                                            .disabled(busy)
                                            .on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    this.download_model(
                                                        download_id.clone(),
                                                        label.clone(),
                                                        cx,
                                                    );
                                                },
                                            ))
                                    }))
                                    .child(
                                        Button::new(format!("engine-delete-{index}"))
                                            .custom(danger_ghost(cx))
                                            .compact()
                                            .label("Delete")
                                            .disabled(delete_disabled)
                                            .on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    this.delete_model_cache(
                                                        delete_id.clone(),
                                                        delete_label_for_click.clone(),
                                                        cx,
                                                    );
                                                },
                                            )),
                                    ),
                            )
                        },
                    ));

                Some(
                    settings_surface(cx)
                        .child(settings_group_heading(
                            "Local engine",
                            "Models load on demand and release their weights when idle.",
                            cx,
                        ))
                        .child(status_panel)
                        .child(
                            div()
                                .v_flex()
                                .gap_2()
                                .w_full()
                                .child(
                                    div()
                                        .v_flex()
                                        .gap_1()
                                        .w_full()
                                        .child(
                                            Label::new("Available models")
                                                .text_base()
                                                .font_weight(FontWeight::MEDIUM),
                                        )
                                        .child(
                                            Label::new("Downloaded models can be selected. Delete removes the cached files.")
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground),
                                        ),
                                )
                                .child(model_list),
                        )
                        .child(field_block(
                            "Model or custom id",
                            None,
                            Input::new(&self.engine_model)
                                .aria_label("Local engine model"),
                            cx,
                        ))
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_3()
                                .w_full()
                                .child(
                                    Button::new("engine-apply")
                                        .primary()
                                        .compact()
                                        .loading(self.engine_applying)
                                        .disabled(apply_disabled)
                                        .label(action)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.apply_engine_model(cx)
                                        })),
                                )
                                .child(
                                    Label::new("Saved to STT Bridge's config.json.")
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .into_any_element(),
                )
            } else {
                Some(
                    settings_surface(cx)
                        .child(settings_group_heading(
                            "Local engine",
                            "STT Bridge is running outside Tenca.",
                            cx,
                        ))
                        .child(
                            Label::new(format!(
                                "STT Bridge is configured for port {}. Point the endpoint at http://127.0.0.1:{}/v1 to use the local engine, or keep this port for another local server.",
                                engine_status.port, engine_status.port
                            ))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground),
                        )
                        .into_any_element(),
                )
            }
    }
}
