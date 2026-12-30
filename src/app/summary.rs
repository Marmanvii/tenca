use crate::app::prelude::*;
use crate::app::views::ghost_button;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn undo_summary_replace(&mut self, cx: &mut Context<Self>) {
        let Some(undo) = self.undo_summary.as_ref() else {
            return;
        };
        let path = undo.path.clone();
        let markdown = undo.markdown.clone();
        let model = undo.model.clone().unwrap_or_default();
        let summary_language = undo.summary_language.clone();
        if let Err(err) = meeting::write_summary(&path, &markdown, &model) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        if let Err(err) = meeting::write_summary_language(&path, summary_language.as_deref()) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.undo_summary = None;
        self.summary_error = None;
        self.reload_meeting(&path, cx);
    }

    pub(crate) fn apply_summary_preset(
        &mut self,
        base_url: &str,
        model: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.config.summary.base_url = base_url.to_string();
        self.config.summary.model = model.to_string();
        self.config.save();
        let endpoint = self.config.summary.base_url.clone();
        let model = self.config.summary.model.clone();
        self.summary_endpoint
            .update(cx, |state, cx| state.set_value(endpoint, window, cx));
        self.summary_model
            .update(cx, |state, cx| state.set_value(model, window, cx));
        cx.notify();
    }

    pub(crate) fn select_summary_preset(&mut self, id: &str, cx: &mut Context<Self>) {
        self.config.summary.preset = id.to_string();
        self.config.save();
        cx.notify();
    }

    pub(crate) fn open_summary_preset_editor(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (name, instructions) = match index {
            Some(index) => match self.config.summary.presets.get(index) {
                Some(preset) => (preset.name.clone(), preset.instructions.clone()),
                None => return,
            },
            None => (String::new(), String::new()),
        };
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name)
                .placeholder(tr!("e.g. Client update"))
        });
        let instructions_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(instructions)
                .placeholder(tr!(
                    "Describe the sections, tone and length for the summary"
                ))
                .auto_grow(3, 8)
        });
        let focus = name_input.read(cx).focus_handle(cx);
        self.summary_preset_draft = Some(PresetDraft {
            index,
            name: name_input,
            instructions: instructions_input,
            error: None,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn save_summary_preset_editor(&mut self, cx: &mut Context<Self>) {
        let Some((index, name, instructions)) = self.summary_preset_draft.as_ref().map(|draft| {
            (
                draft.index,
                draft.name.read(cx).value().trim().to_string(),
                draft.instructions.read(cx).value().trim().to_string(),
            )
        }) else {
            return;
        };
        if name.is_empty() {
            if let Some(draft) = self.summary_preset_draft.as_mut() {
                draft.error = Some(PresetError::Name);
            }
            cx.notify();
            return;
        }
        if instructions.is_empty() {
            if let Some(draft) = self.summary_preset_draft.as_mut() {
                draft.error = Some(PresetError::Instructions);
            }
            cx.notify();
            return;
        }
        let duplicate = summarize::builtin_presets()
            .iter()
            .any(|preset| preset.name.eq_ignore_ascii_case(&name))
            || self
                .config
                .summary
                .presets
                .iter()
                .enumerate()
                .any(|(i, preset)| Some(i) != index && preset.name.eq_ignore_ascii_case(&name));
        if duplicate {
            if let Some(draft) = self.summary_preset_draft.as_mut() {
                draft.error = Some(PresetError::Duplicate);
            }
            cx.notify();
            return;
        }
        match index {
            Some(index) if index < self.config.summary.presets.len() => {
                let preset = &mut self.config.summary.presets[index];
                preset.name = name;
                preset.instructions = instructions;
            }
            _ => {
                let Some(preset) =
                    summarize::custom_preset(&name, &instructions, &self.config.summary.presets)
                else {
                    return;
                };
                self.config.summary.preset = preset.id.clone();
                self.config.summary.presets.push(preset);
            }
        }
        self.config.save();
        self.summary_preset_draft = None;
        cx.notify();
    }

    pub(crate) fn delete_summary_preset(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.config.summary.presets.len() {
            return;
        }
        let removed = self.config.summary.presets.remove(index);
        if self.config.summary.preset == removed.id {
            self.config.summary.preset = DEFAULT_SUMMARY_PRESET.to_string();
        }
        if self
            .summary_preset_draft
            .as_ref()
            .and_then(|draft| draft.index)
            == Some(index)
        {
            self.summary_preset_draft = None;
        } else if let Some(draft) = self.summary_preset_draft.as_mut() {
            if let Some(current) = draft.index {
                if current > index {
                    draft.index = Some(current - 1);
                }
            }
        }
        self.config.save();
        cx.notify();
    }

    pub(crate) fn summary_preset_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let active = summarize::active_preset(&self.config.summary);
        let active_id = active.id.clone();
        let active_name = summarize::preset_choice_name(&active);
        let active_label = tr!("Preset: {name}", name = active_name.clone());
        let presets = summarize::presets(&self.config.summary);
        let muted = cx.theme().muted_foreground;
        let weak = cx.weak_entity();
        ghost_button("summary-preset-menu")
            .flex_shrink_0()
            .dropdown_caret(true)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Label::new(tr!("Preset").to_uppercase())
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted),
                    )
                    .child(Label::new(active_name).text_sm().font_weight(FontWeight::MEDIUM)),
            )
            .accessibility_label(active_label)
            .tooltip(tr!("Choose how the summary is written"))
            .dropdown_menu(move |mut menu, _, _| {
                for preset in &presets {
                    let id = preset.id.clone();
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(summarize::preset_choice_name(preset))
                            .checked(preset.id == active_id)
                            .on_click(move |_, _, cx| {
                                let id = id.clone();
                                let _ = weak.update(cx, |this, cx| {
                                    this.select_summary_preset(&id, cx);
                                });
                            }),
                    );
                }
                let weak = weak.clone();
                menu.separator().item(
                    PopupMenuItem::new(tr!("Manage presets…"))
                        .icon(IconName::Settings)
                        .on_click(move |_, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.route = Route::Settings;
                                this.settings_section = SettingsSection::Summary;
                                this.refresh_summary_models(cx);
                                cx.notify();
                            });
                        }),
                )
            })
            .into_any_element()
    }

    pub(crate) fn summary_language_button(
        &self,
        path: &Path,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (detected, selected) = match self.viewing.as_ref() {
            Some(open) => (
                summarize::meeting_language(&open.meeting),
                open.meeting
                    .summary_language
                    .as_deref()
                    .and_then(Language::from_code),
            ),
            None => (None, None),
        };
        let auto_label = match detected {
            Some(language) => tr!("Meeting language ({language})", language = language.name()),
            None => tr!("Meeting language"),
        };
        let auto_value = match detected {
            Some(language) => language.name().to_string(),
            None => tr!("Meeting language"),
        };
        let label = match selected {
            Some(language) => language.native_name().to_string(),
            None => auto_label.clone(),
        };
        let value = match selected {
            Some(language) => language.native_name().to_string(),
            None => auto_value,
        };
        let language_label = tr!("Language: {language}", language = label);
        let generating = self.summary_target.as_deref() == Some(path);
        let muted = cx.theme().muted_foreground;
        let weak = cx.weak_entity();
        let path = path.to_path_buf();
        ghost_button("summary-language-menu")
            .flex_shrink_0()
            .dropdown_caret(true)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Label::new(tr!("Language").to_uppercase())
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted),
                    )
                    .child(Label::new(value).text_sm().font_weight(FontWeight::MEDIUM)),
            )
            .accessibility_label(language_label)
            .tooltip(tr!("Choose the summary language"))
            .disabled(generating)
            .dropdown_menu(move |mut menu, _, _| {
                let item_weak = weak.clone();
                let item_path = path.clone();
                menu = menu.item(
                    PopupMenuItem::new(auto_label.clone())
                        .checked(selected.is_none())
                        .on_click(move |_, _, cx| {
                            let item_path = item_path.clone();
                            let _ = item_weak.update(cx, |this, cx| {
                                this.select_summary_language(item_path, None, cx);
                            });
                        }),
                );
                for language in Language::ALL {
                    let item_weak = weak.clone();
                    let item_path = path.clone();
                    menu = menu.item(
                        PopupMenuItem::new(language.native_name())
                            .checked(selected == Some(language))
                            .on_click(move |_, _, cx| {
                                let item_path = item_path.clone();
                                let _ = item_weak.update(cx, |this, cx| {
                                    this.select_summary_language(item_path, Some(language), cx);
                                });
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(crate) fn select_summary_language(
        &mut self,
        path: PathBuf,
        language: Option<Language>,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .viewing
            .as_ref()
            .and_then(|open| open.meeting.summary_language.as_deref())
            .and_then(Language::from_code);
        if current == language {
            return;
        }
        let previous_language = self
            .viewing
            .as_ref()
            .and_then(|open| open.meeting.summary_language.clone());
        if let Err(err) = meeting::write_summary_language(&path, language.map(Language::code)) {
            self.notice = Some(Notice::error(err.to_string(), None));
            cx.notify();
            return;
        }
        self.reload_meeting(&path, cx);
        let has_summary = self
            .viewing
            .as_ref()
            .and_then(|open| open.meeting.summary.as_ref())
            .is_some_and(|summary| !summary.markdown.trim().is_empty());
        if has_summary {
            self.generate_summary_with_language(path, Some(previous_language), cx);
        }
    }

    pub(crate) fn generate_summary(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.generate_summary_with_language(path, None, cx);
    }

    fn generate_summary_with_language(
        &mut self,
        path: PathBuf,
        undo_language: Option<Option<String>>,
        cx: &mut Context<Self>,
    ) {
        if self.summary_target.is_some() {
            return;
        }
        let settings = self.config.summary.clone();
        if !summarize::configured(&settings) {
            self.summary_error = Some((
                path,
                tr!("Set a summary endpoint and model in Settings first."),
            ));
            cx.notify();
            return;
        }
        let mut meeting = match meeting::read(&path) {
            Ok(meeting) => meeting,
            Err(err) => {
                self.summary_error = Some((path, err.to_string()));
                cx.notify();
                return;
            }
        };
        if meeting.language.is_none() {
            if let Some(language) = summarize::meeting_language(&meeting) {
                meeting.language = Some(language.code().to_string());
                if let Err(err) = meeting::write_language(&path, language.code()) {
                    self.summary_error = Some((path, err.to_string()));
                    cx.notify();
                    return;
                }
            }
        }
        if !summarize::has_content(&meeting) {
            self.summary_error = Some((
                path,
                tr!("Nothing to summarize yet. This meeting has no transcript or notes."),
            ));
            cx.notify();
            return;
        }
        let previous = meeting
            .summary
            .clone()
            .filter(|summary| !summary.markdown.trim().is_empty());
        let previous_language = undo_language.unwrap_or_else(|| meeting.summary_language.clone());
        self.summary_error = None;
        self.summary_target = Some(path.clone());
        cx.notify();
        let active_path = path.clone();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let markdown = summarize::summarize(&settings, &meeting)?;
                        meeting::write_summary(&path, &markdown, &settings.model)?;
                        Ok::<(), anyhow::Error>(())
                    })
                    .await;
                this.update(&mut cx, |this, cx| {
                    this.summary_target = None;
                    match result {
                        Ok(()) => {
                            this.summary_error = None;
                            if let Route::Meeting(current) = &this.route {
                                if current == &active_path {
                                    if let Some(open) = this.viewing.as_mut() {
                                        open.meeting =
                                            meeting::read(&active_path).unwrap_or_default();
                                    }
                                }
                            }
                            this.undo_summary = previous.clone().map(|previous| UndoSummary {
                                id: next_toast_id(),
                                path: active_path.clone(),
                                markdown: previous.markdown,
                                model: previous.model,
                                summary_language: previous_language.clone(),
                            });
                            this.refresh_sessions(cx);
                        }
                        Err(err) => {
                            this.summary_error = Some((active_path, err.to_string()));
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}
