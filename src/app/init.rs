use crate::app::prelude::*;
use crate::app::summary_model_list::SummaryModelList;
use crate::app::util::*;
use crate::app::*;

impl Tenca {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut config = Config::load();
        tenca::i18n::set_language(config.ui.language);
        let engine = Engine::new();
        let engine_models = Engine::registry();
        let model_ids: Vec<String> = engine_models.iter().map(|model| model.id.clone()).collect();
        let model_cache = tenca::engine::cached_model_ids(&model_ids);
        let model_downloads = engine.downloads();
        let local = match config.engine_mode {
            Some(EngineMode::Local) => true,
            Some(EngineMode::External) => false,
            None => {
                tenca::engine::local_endpoint_port(&config.base_url)
                    == Some(engine.shared_config().port)
            }
        };
        if config.engine_mode.is_none() {
            config.engine_mode = Some(if local {
                EngineMode::Local
            } else {
                EngineMode::External
            });
        }
        engine.set_local_managed(local);
        let initial_base = if local {
            engine.local_endpoint()
        } else {
            config.base_url.clone()
        };
        let engine_status = engine.status(&initial_base);
        let endpoint = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.base_url.clone())
                .placeholder("https://api.example.com/v1")
        });
        let engine_model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(engine.configured_model())
                .placeholder("CohereLabs/cohere-transcribe-2.0")
        });
        let remote_model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.remote.model.clone())
                .placeholder(config.remote.provider.default_model())
        });
        let remote_key = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.remote.api_key.clone())
                .placeholder(tr!("API key"))
                .masked(true)
        });
        let remote_language = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.remote.language.clone())
                .placeholder(tr!("Auto or e.g. es"))
        });
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("Search meetings")));
        let note_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr!("Write a note…"))
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .autocorrect(true)
        });
        let chat_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr!("Ask about this meeting…"))
                .auto_grow(1, 3)
                .submit_on_enter(true)
        });
        let live_chat_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(tr!("Ask about what has been transcribed…"))
                .auto_grow(1, 3)
                .submit_on_enter(true)
        });
        let transcript = cx.new(|_| LiveTranscript::new());
        let notes_weak = cx.weak_entity();
        let notes_view = cx.new(move |_| crate::app::views::live::LiveNotesCache::new(notes_weak));
        let sidebar_weak = cx.weak_entity();
        let sidebar_view =
            cx.new(move |_| crate::app::views::sidebar::SidebarCache::new(sidebar_weak));
        let summary_endpoint = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.summary.base_url.clone())
                .placeholder("https://openrouter.ai/api/v1")
        });
        let summary_model = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.summary.model.clone())
                .placeholder("openai/gpt-4o-mini")
        });
        let summary_model_list = {
            let input = summary_model.clone();
            cx.new(|cx| ListState::new(SummaryModelList::new(input), window, cx))
        };
        let summary_key = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(config.summary.api_key.clone())
                .placeholder("sk-...")
                .masked(true)
        });
        let subscriptions = vec![
            cx.subscribe_in(&summary_endpoint, window, {
                let summary_endpoint = summary_endpoint.clone();
                move |this, _, event: &InputEvent, _window, cx| match event {
                    InputEvent::Change => {
                        this.config.summary.base_url =
                            summary_endpoint.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                    InputEvent::Blur => this.refresh_summary_models(cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(&summary_model, window, {
                let summary_model = summary_model.clone();
                move |this, _, event: &InputEvent, _window, cx| match event {
                    InputEvent::Change => {
                        this.config.summary.model =
                            summary_model.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                    InputEvent::Focus => this.refresh_summary_models(cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(&summary_key, window, {
                let summary_key = summary_key.clone();
                move |this, _, event: &InputEvent, _window, cx| match event {
                    InputEvent::Change => {
                        this.config.summary.api_key =
                            summary_key.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                    InputEvent::Blur => this.refresh_summary_models(cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(&note_input, window, {
                move |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { shift: false, .. } = event {
                        this.add_note(window, cx);
                    }
                }
            }),
            cx.subscribe_in(&chat_input, window, {
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { shift: false, .. } => this.send_chat(window, cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(&live_chat_input, window, {
                move |this, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { shift: false, .. } => this.send_live_chat(window, cx),
                    _ => {}
                }
            }),
            cx.subscribe_in(&engine_model, window, {
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.apply_engine_model(cx);
                    }
                }
            }),
            cx.subscribe_in(&query, window, {
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.apply_search(cx);
                        cx.notify();
                    }
                }
            }),
            cx.subscribe_in(&endpoint, window, {
                let endpoint = endpoint.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.base_url = endpoint.read(cx).value().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&remote_model, window, {
                let remote_model = remote_model.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.remote.model = remote_model.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&remote_key, window, {
                let remote_key = remote_key.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.remote.api_key = remote_key.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
            cx.subscribe_in(&remote_language, window, {
                let remote_language = remote_language.clone();
                move |this, _, event: &InputEvent, _window, cx| {
                    if let InputEvent::Change = event {
                        this.config.remote.language =
                            remote_language.read(cx).value().trim().to_string();
                        this.config.save();
                    }
                }
            }),
        ];
        let initial_sessions = session::list();
        let mut this = Self {
            config,
            endpoint,
            engine,
            engine_model,
            remote_model,
            remote_key,
            remote_language,
            engine_models,
            model_cache,
            model_downloads,
            engine_status,
            engine_applying: false,
            query,
            title_input: None,
            subscriptions,
            notice: None,
            toast_closing: HashSet::new(),
            toast_scheduled: HashSet::new(),
            meters: None,
            mic_silent: false,
            transcript,
            notes_view,
            sidebar_view,
            handle: None,
            finishing: None,
            session: None,
            sessions: initial_sessions.clone(),
            search_query: String::new(),
            search_results: initial_sessions,
            meetings_filter: MeetingsFilter::All,
            meetings_sort: MeetingsSort::Newest,
            meetings_page: 1,
            viewing: None,
            route: Route::Meetings,
            live: false,
            started: None,
            tab: Tab::Transcript,
            settings_section: SettingsSection::Transcription,
            renaming: false,
            note_input,
            note_focus_pending: false,
            notes: Vec::new(),
            transcript_scroll: ScrollHandle::new(),
            editing_note: None,
            editing_note_live: false,
            note_edit: None,
            note_edit_subscription: None,
            summary_endpoint,
            summary_model,
            summary_model_list,
            summary_models_generation: 0,
            summary_models_key: None,
            summary_models_loading: false,
            summary_models_loaded: false,
            summary_key,
            summary_target: None,
            summary_error: None,
            summary_preset_draft: None,
            chat_input,
            chat_history_scroll: ScrollHandle::new(),
            chats: HashMap::new(),
            chat_open: false,
            chat_history_open: false,
            chat_anim_seq: 0,
            chat_pending: None,
            chat_error: None,
            chat_load_errors: HashMap::new(),
            chat_clear_confirm: false,
            live_chat: chat_core::ChatThread::default(),
            live_chat_input,
            live_chat_scroll: ScrollHandle::new(),
            live_chat_pending: None,
            live_chat_error: None,
            live_chat_clear_pending: false,
            live_chat_request_seq: 0,
            focus_handle: cx.focus_handle(),
            speaker: SpeakerFilter::All,
            confirm_delete: false,
            live_scroll: ScrollHandle::new(),
            live_page_scroll: ScrollHandle::new(),
            checking: false,
            update: UpdateState::Idle,
            auto_updates_started: false,
            update_in_flight: false,
            confirm_uninstall: false,
            delete_meetings: false,
            playback: None,
            confirm_audio_delete: false,
            undo_note: None,
            undo_summary: None,
            copied: None,
            copied_seq: 0,
            note_collapse: None,
            note_collapse_at: None,
            note_enter: None,
            live_ticker_windows: Vec::new(),
            live_tick_last: None,
            live_notes_motion: false,
            pulse_seen: HashMap::new(),
            follow_playback: true,
            audio_bar_bounds: Rc::new(Cell::new(Bounds::default())),
            download_rates: HashMap::new(),
            main_window: window.window_handle(),
            main_visible: window.visibility().is_visible(),
            main_active: window.is_window_active(),
            _visibility: None,
            _activation: None,
            control_window: None,
            control_opening: false,
            control_pos: None,
            tray: None,
        };
        let saved_appearance = this.config.ui.appearance;
        crate::app::theme::apply(saved_appearance, Some(&mut *window), cx);
        let appearance_observer = cx.observe_window_appearance(window, |this, window, cx| {
            if this.config.ui.appearance == AppearanceMode::System {
                let target: ThemeMode = window.appearance().into();
                if Theme::global(cx).is_dark() != target.is_dark() {
                    crate::app::theme::apply(AppearanceMode::System, Some(window), cx);
                }
            }
        });
        this.subscriptions.push(appearance_observer);
        if !this.config.onboarded {
            this.route = Route::Welcome;
        }
        let engine = this.engine.clone();
        let quit = cx.on_app_quit(move |this, _cx| {
            this.stop_playback();
            this.tray.take();
            if let Some(handle) = this.handle.take() {
                handle.cancel();
                handle.stop();
            }
            engine.shutdown();
            async {}
        });
        this.subscriptions.push(quit);
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |tenca, cx| {
                if tenca.handle.is_some() || tenca.finishing.is_some() {
                    if tenca.handle.is_some() && tenca.finishing.is_none() {
                        tenca.notice = Some(Notice::warning_key(
                            "Stop the recording before closing this window.",
                        ));
                        cx.notify();
                    }
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        this.watch_engine(cx);
        this.start_auto_updates(cx);
        match tray::Tray::new() {
            Ok((tray, actions)) => {
                this.tray = Some(tray);
                this.watch_tray(actions, cx);
            }
            Err(err) => eprintln!("tray: {err:#}"),
        }
        this.sync_tray();
        window.focus(&this.focus_handle, cx);
        match std::env::var("TENCA_VIEW").as_deref() {
            Ok("settings") => this.route = Route::Settings,
            Ok(view @ ("meeting" | "transcript" | "notes" | "summary")) => {
                if let Some(entry) = this.sessions.first().cloned() {
                    let path = entry.path.clone();
                    this.attach_title(&path, title_of(&entry), window, cx);
                    this.viewing = Some(Open {
                        meeting: meeting::read(&path).unwrap_or_default(),
                    });
                    this.tab = match view {
                        "notes" => Tab::Notes,
                        "summary" => Tab::Summary,
                        _ => Tab::Transcript,
                    };
                    this.route = Route::Meeting(path.clone());
                    this.load_chat_for(&path);
                }
            }
            _ => {}
        }
        this
    }
}
