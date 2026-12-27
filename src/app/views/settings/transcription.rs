use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn settings_transcription(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let local_mode = self.local_mode();
        let mode_busy = self.checking || self.engine_applying || self.handle.is_some();
        let transcription_mode = self.config.transcription_mode;
        let engine_section = self.settings_local_engine(cx);

        let mut transcription = div()
            .v_flex()
            .gap_6()
            .w_full()
            .child(
                div()
                    .v_flex()
                    .gap_3()
                    .w_full()
                    .child(settings_group_heading(
                        tr!("Source"),
                        tr!("Choose where Tenca sends meeting audio for transcription."),
                        cx,
                    ))
                    .child(
                        div()
                            .h_flex()
                            .items_stretch()
                            .gap_3()
                            .w_full()
                            .child(settings_option(
                                "engine-mode-local",
                                IconName::Laptop,
                                tr!("Local engine"),
                                tr!("Runs the shared engine and model on this Mac."),
                                local_mode,
                                mode_busy,
                                cx,
                                |this, _, cx| {
                                    this.set_engine_mode(EngineMode::Local, cx)
                                },
                            ))
                            .child(settings_option(
                                "engine-mode-external",
                                IconName::Cloud,
                                tr!("External endpoint"),
                                tr!("Sends audio to a remote transcription provider."),
                                !local_mode,
                                mode_busy,
                                cx,
                                |this, _, cx| {
                                    this.set_engine_mode(EngineMode::External, cx)
                                },
                            )),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_3()
                    .w_full()
                    .child(settings_group_heading(
                        tr!("Mode"),
                        tr!("Pick when the transcript is written."),
                        cx,
                    ))
                    .child(
                        div()
                            .h_flex()
                            .items_stretch()
                            .gap_3()
                            .w_full()
                            .child(settings_option(
                                "transcription-mode-streaming",
                                IconName::AudioWaveform,
                                tr!("Streaming"),
                                tr!("Transcript lines appear while the meeting runs."),
                                transcription_mode == TranscriptionMode::Streaming,
                                mode_busy,
                                cx,
                                |this, _, cx| {
                                    this.set_transcription_mode(
                                        TranscriptionMode::Streaming,
                                        cx,
                                    )
                                },
                            ))
                            .child(settings_option(
                                "transcription-mode-batch",
                                IconName::FileClock,
                                tr!("Batch"),
                                tr!("Records both channels and transcribes when you stop."),
                                transcription_mode == TranscriptionMode::Batch,
                                mode_busy,
                                cx,
                                |this, _, cx| {
                                    this.set_transcription_mode(
                                        TranscriptionMode::Batch,
                                        cx,
                                    )
                                },
                            )),
                    ),
            );

        if let Some(engine) = engine_section {
            transcription = transcription.child(engine);
        }
        if !local_mode {
            let provider = self.config.remote.provider;
            let model_help = tr!("Leave blank for {model}.", model = provider.default_model());
            transcription = transcription.child(
                settings_surface(cx)
                    .child(settings_group_heading(
                        tr!("External endpoint"),
                        tr!("Audio is sent to the configured HTTP provider."),
                        cx,
                    ))
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .w_full()
                            .child(
                                Label::new(tr!("Provider"))
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .w_full()
                                    .children(RemoteProvider::ALL.iter().copied().map(
                                        |option| {
                                            Button::new(format!(
                                                "remote-provider-{}",
                                                option.slug()
                                            ))
                                            .outline()
                                            .compact()
                                            .selected(option == provider)
                                            .toggled(option == provider)
                                            .label(option.label())
                                            .disabled(mode_busy)
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| {
                                                    this.set_remote_provider(
                                                        option, window, cx,
                                                    )
                                                },
                                            ))
                                            .into_any_element()
                                        },
                                    )),
                            )
                            .child(
                                Label::new(provider.description())
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .child(field_block(
                        tr!("Endpoint"),
                        Some(&tr!("Base URL. The provider route is added when sending.")),
                        Input::new(&self.endpoint)
                            .aria_label(tr!("Transcription endpoint")),
                        cx,
                    ))
                    .child(field_block(
                        tr!("Model"),
                        Some(model_help.as_str()),
                        Input::new(&self.remote_model)
                            .aria_label(tr!("Transcription model")),
                        cx,
                    ))
                    .child(field_block(
                        tr!("API key"),
                        Some((if provider.needs_api_key() {
                            tr!("Required. Kept in config.json.")
                        } else {
                            tr!("Optional for compatible servers. Kept in config.json.")
                        })
                        .as_str()),
                        Input::new(&self.remote_key)
                            .mask_toggle()
                            .aria_label(tr!("Transcription API key")),
                        cx,
                    ))
                    .child(field_block(
                        tr!("Language"),
                        Some(&tr!("Optional code such as es, or multi for Deepgram. Blank or auto sends no language.")),
                        Input::new(&self.remote_language)
                            .aria_label(tr!("Transcription language")),
                        cx,
                    )),
            );
        }
        transcription.into_any_element()
    }
}
