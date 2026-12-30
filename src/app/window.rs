use crate::app::control::{control_window_kind, RecordingControl};
use crate::app::prelude::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn set_language(
        &mut self,
        language: Language,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.ui.language == language {
            return;
        }
        self.config.ui.language = language;
        self.config.save();
        tenca::i18n::set_language(language);
        self.remote_key.update(cx, |state, cx| {
            state.set_placeholder(tr!("API key"), window, cx);
        });
        self.remote_language.update(cx, |state, cx| {
            state.set_placeholder(tr!("Auto or e.g. es"), window, cx);
        });
        self.query.update(cx, |state, cx| {
            state.set_placeholder(tr!("Search meetings"), window, cx);
        });
        self.note_input.update(cx, |state, cx| {
            state.set_placeholder(tr!("Write a note…"), window, cx);
        });
        self.chat_input.update(cx, |state, cx| {
            state.set_placeholder(tr!("Ask about this meeting…"), window, cx);
        });
        self.live_chat_input.update(cx, |state, cx| {
            state.set_placeholder(
                tr!("Ask about what has been transcribed…"),
                window,
                cx,
            );
        });
        if let Some(draft) = self.summary_preset_draft.as_ref() {
            let name = draft.name.clone();
            let instructions = draft.instructions.clone();
            name.update(cx, |state, cx| {
                state.set_placeholder(tr!("e.g. Client update"), window, cx);
            });
            instructions.update(cx, |state, cx| {
                state.set_placeholder(
                    tr!("Describe the sections, tone and length for the summary"),
                    window,
                    cx,
                );
            });
        }
        if let Some(tray) = self.tray.as_mut() {
            tray.refresh_labels();
        }
        self.sync_tray();
        cx.refresh_windows();
        cx.notify();
    }

    pub(crate) fn visibility_changed(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.main_visible == visible {
            return;
        }
        self.main_visible = visible;
        self.sync_control_window(cx);
    }

    pub(crate) fn sync_control_window(&mut self, cx: &mut Context<Self>) {
        let recording = self.handle.is_some() && self.finishing.is_none();
        let show = recording && (!self.main_visible || !self.main_active);
        if show {
            self.show_control_window(cx);
        } else {
            self.close_control_window(cx);
        }
    }

    pub(crate) fn sync_tray(&mut self) {
        let Some(tray) = self.tray.as_mut() else {
            return;
        };
        let status = if self.finishing.is_some() {
            tray::TrayStatus::Finishing
        } else if self.handle.is_some() {
            tray::TrayStatus::Recording {
                elapsed: self
                    .started
                    .map(|started| started.elapsed().as_secs())
                    .unwrap_or(0),
            }
        } else if self.checking {
            tray::TrayStatus::Starting
        } else {
            tray::TrayStatus::Idle
        };
        tray.set_status(status);
    }

    pub(crate) fn watch_tray(
        &mut self,
        actions: Receiver<tray::TrayAction>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(60))
                        .await;
                    for action in actions.try_iter() {
                        match action {
                            tray::TrayAction::Open => {
                                let window = match this.update(&mut cx, |this, _| this.main_window)
                                {
                                    Ok(window) => window,
                                    Err(_) => return,
                                };
                                platform::restore_minimized();
                                let _ = window.update(&mut cx, |_, window, cx| {
                                    cx.activate(true);
                                    window.activate_window();
                                });
                            }
                            tray::TrayAction::Toggle => {
                                let window = match this.update(&mut cx, |this, cx| {
                                    if this.finishing.is_some() || this.checking {
                                        return None;
                                    }
                                    if this.handle.is_some() {
                                        return Some(this.main_window);
                                    }
                                    this.start(cx);
                                    None
                                }) {
                                    Ok(window) => window,
                                    Err(_) => return,
                                };
                                if let Some(window) = window {
                                    let weak = this.clone();
                                    let _ = window.update(&mut cx, |_, window, cx| {
                                        let _ = weak.update(cx, |this, cx| this.stop(window, cx));
                                    });
                                }
                            }
                            tray::TrayAction::Quit => {
                                let _ = this.update(&mut cx, |_, cx| cx.quit());
                                return;
                            }
                        }
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn show_control_window(&mut self, cx: &mut Context<Self>) {
        self.show_control_window_kind(cx, true);
    }

    pub(crate) fn show_control_window_kind(
        &mut self,
        cx: &mut Context<Self>,
        allow_layer_shell: bool,
    ) {
        if self.control_window.is_some() || self.control_opening {
            return;
        }
        self.control_opening = true;
        let main = cx.entity();
        let main_window = self.main_window;
        let Some(meters) = self.meters.clone() else {
            self.control_opening = false;
            return;
        };
        let meters_id = meters.entity_id();
        let use_layer_shell = cfg!(target_os = "linux")
            && allow_layer_shell
            && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
        let retry_fallback = use_layer_shell;
        let display = cx
            .primary_display()
            .or_else(|| cx.displays().into_iter().next());
        let screen_size = display
            .as_ref()
            .map(|display| display.bounds().size)
            .unwrap_or_else(|| size(px(1280.), px(800.)));
        let initial_pos = RecordingControl::clamp_bar_position(
            self.control_pos.unwrap_or_else(|| {
                point(
                    (screen_size.width - px(440.) - px(20.)).max(px(0.)),
                    px(20.),
                )
            }),
            screen_size,
        );
        // gpui-component's Linux client-decoration frame reserves 20px on each
        // side for its shadow. Non-layer floating windows still use the Root
        // wrapper, so include that padding in their outer size. The Wayland
        // layer-shell overlay is rootless, fills the output, and positions the
        // bar itself so it can be dragged inside the transparent surface.
        let frame_inset = if cfg!(target_os = "linux") { 20. } else { 0. };
        let window_size = if use_layer_shell {
            screen_size
        } else {
            size(px(440. + frame_inset * 2.), px(76. + frame_inset * 2.))
        };
        let bounds = if use_layer_shell {
            Bounds::new(point(px(0.), px(0.)), screen_size)
        } else {
            let edge = px(20. - frame_inset);
            display
                .as_ref()
                .map(|display| {
                    let area = display.visible_bounds();
                    Bounds::new(
                        point(area.right() - window_size.width - edge, area.top() + edge),
                        window_size,
                    )
                })
                .unwrap_or_else(|| Bounds::centered(None, window_size, cx))
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: if use_layer_shell {
                None
            } else {
                Some(TitlebarOptions {
                    title: Some(tr!("Tenca recording").into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                })
            },
            window_background: if cfg!(target_os = "macos") {
                WindowBackgroundAppearance::Opaque
            } else {
                WindowBackgroundAppearance::Transparent
            },
            focus: false,
            show: true,
            kind: control_window_kind(use_layer_shell),
            is_movable: !use_layer_shell,
            app_owns_titlebar_drag: !use_layer_shell,
            is_resizable: false,
            is_minimizable: false,
            window_min_size: Some(window_size),
            app_id: Some("tenca".into()),
            window_decorations: Some(WindowDecorations::Client),
            // The overlay is never an OS-focused window, so GPUI would otherwise
            // throttle its redraws to the inactive frame interval while dragging.
            inactive_frame_interval: None,
            low_power_frame_interval: None,
            thermal_frame_interval: None,
            ..Default::default()
        };
        let handle_task: Task<Option<AnyWindowHandle>> = if use_layer_shell {
            let open = cx.open_window(options, move |window, cx| {
                let entity = cx.new(|cx| {
                    RecordingControl::new(main, main_window, true, initial_pos, meters, cx)
                });
                let bar_rect = Bounds::new(initial_pos, size(px(440.), px(76.)));
                window.set_input_region(Some(&[bar_rect]));
                entity
            });
            cx.spawn(
                move |_this: WeakEntity<Self>, _cx: &mut AsyncApp| async move {
                    match open.await {
                        Ok(handle) => Some(handle.into()),
                        Err(_) => None,
                    }
                },
            )
        } else {
            let open = gpui_kit::open_window(options, cx, move |window, cx| {
                #[cfg(target_os = "macos")]
                window.set_native_titlebar_visibility(false);
                #[cfg(not(target_os = "macos"))]
                let _ = window;
                cx.new(|cx| {
                    RecordingControl::new(
                        main,
                        main_window,
                        false,
                        point(px(0.), px(0.)),
                        meters,
                        cx,
                    )
                })
            });
            cx.spawn(
                move |_this: WeakEntity<Self>, _cx: &mut AsyncApp| async move {
                    match open.await {
                        Ok((handle, _)) => Some(handle),
                        Err(_) => None,
                    }
                },
            )
        };
        cx.spawn(move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                let handle = handle_task.await;
                let keep = this
                    .update(&mut cx, |this, cx| {
                        if handle.is_none() && retry_fallback {
                            this.control_opening = false;
                            this.show_control_window_kind(cx, false);
                            return false;
                        }
                        this.control_opening = false;
                        let Some(handle) = handle else {
                            return false;
                        };
                        if this.handle.is_some()
                            && this.finishing.is_none()
                            && this.control_window.is_none()
                            && this
                                .meters
                                .as_ref()
                                .is_some_and(|current| current.entity_id() == meters_id)
                        {
                            this.control_window = Some(handle);
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    if let Some(handle) = handle {
                        let _ = handle.update(&mut cx, |_, window, _| window.remove_window());
                    }
                    let _ = this.update(&mut cx, |this, cx| {
                        if this.handle.is_some()
                            && this.finishing.is_none()
                            && this.control_window.is_none()
                            && this
                                .meters
                                .as_ref()
                                .is_some_and(|current| current.entity_id() != meters_id)
                        {
                            this.sync_control_window(cx);
                        }
                    });
                }
            }
        })
        .detach();
    }

    pub(crate) fn close_control_window(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.control_window.take() {
            let window_id = handle.window_id().as_u64();
            self.live_ticker_windows.retain(|id| *id != window_id);
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}
