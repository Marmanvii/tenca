use crate::app::meters::AudioMeters;
use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

pub(crate) struct RecordingControl {
    main: Entity<Tenca>,
    main_window: AnyWindowHandle,
    meters: Entity<AudioMeters>,
    _observe: Subscription,
    _observe_meters: Subscription,
    overlay: bool,
    bar_pos: Point<Pixels>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
}

impl RecordingControl {
    pub(crate) fn new(
        main: Entity<Tenca>,
        main_window: AnyWindowHandle,
        overlay: bool,
        bar_pos: Point<Pixels>,
        meters: Entity<AudioMeters>,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&main, |_, _, cx| cx.notify());
        let observe_meters = cx.observe(&meters, |_, _, cx| cx.notify());
        Self {
            main,
            main_window,
            meters,
            _observe: observe,
            _observe_meters: observe_meters,
            overlay,
            bar_pos,
            drag: None,
        }
    }

    pub(crate) fn clamp_bar_position(
        pos: Point<Pixels>,
        area: gpui_kit::Size<Pixels>,
    ) -> Point<Pixels> {
        let max_x = (area.width - px(440.)).max(px(0.));
        let max_y = (area.height - px(76.)).max(px(0.));
        point(pos.x.max(px(0.)).min(max_x), pos.y.max(px(0.)).min(max_y))
    }

    fn start_drag(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.overlay {
            window.start_window_move();
            return;
        }
        self.drag = Some((event.position, self.bar_pos));
        // Accept pointer motion anywhere on the transparent overlay while dragging.
        window.set_input_region(None);
        cx.notify();
    }

    fn drag_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((origin, start_pos)) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_drag(window, cx);
            return;
        }
        let desired = point(
            start_pos.x + (event.position.x - origin.x),
            start_pos.y + (event.position.y - origin.y),
        );
        let pos = Self::clamp_bar_position(desired, window.viewport_size());
        if pos != self.bar_pos {
            self.bar_pos = pos;
            cx.notify();
        }
    }

    fn finish_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_none() {
            return;
        }
        if self.overlay {
            let rect = Bounds::new(self.bar_pos, size(px(440.), px(76.)));
            window.set_input_region(Some(&[rect]));
            let pos = self.bar_pos;
            self.main
                .update(cx, |tenca, _| tenca.control_pos = Some(pos));
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let main = self.main.clone();
        let _ = self.main_window.update(cx, |_, window, cx| {
            let _ = main.update(cx, |tenca, cx| tenca.stop(window, cx));
        });
    }

    fn open_main(&mut self, cx: &mut Context<Self>) {
        platform::restore_minimized();
        let main = self.main.clone();
        let _ = self.main_window.update(cx, |_, window, cx| {
            let _ = main.update(cx, |tenca, cx| {
                tenca.live = true;
                cx.notify();
            });
            cx.activate(true);
            window.activate_window();
        });
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn control_window_kind(_layer_shell: bool) -> WindowKind {
    WindowKind::PopUp
}

#[cfg(target_os = "linux")]
pub(crate) fn control_window_kind(layer_shell: bool) -> WindowKind {
    if layer_shell {
        WindowKind::LayerShell(gpui_kit::layer_shell::LayerShellOptions {
            namespace: "tenca-control".to_string(),
            layer: gpui_kit::layer_shell::Layer::Overlay,
            anchor: gpui_kit::layer_shell::Anchor::TOP | gpui_kit::layer_shell::Anchor::LEFT,
            exclusive_zone: Some(px(0.)),
            exclusive_edge: None,
            margin: Some((px(0.), px(0.), px(0.), px(0.))),
            keyboard_interactivity: gpui_kit::layer_shell::KeyboardInteractivity::None,
        })
    } else {
        WindowKind::Floating
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn control_window_kind(_layer_shell: bool) -> WindowKind {
    WindowKind::Floating
}

impl Render for RecordingControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.main
            .update(cx, |tenca, cx| tenca.ensure_live_ticker(window, cx));
        let (elapsed, mic, mic_peak, system, system_peak) = {
            let main = self.main.read(cx);
            let meters = self.meters.read(cx);
            (
                main.started
                    .map(|started| started.elapsed().as_secs_f64())
                    .unwrap_or(0.0),
                meters.mic_level(),
                meters.mic_peak(),
                meters.system_level(),
                meters.system_peak(),
            )
        };
        let muted = cx.theme().muted_foreground;
        let mono = cx.theme().mono_font_family.clone();
        let mic_percent = meter_percent(mic);
        let system_percent = meter_percent(system);
        let bar = div()
            .size_full()
            .h_flex()
            .items_center()
            .gap_3()
            .px_4()
            .bg(cx.theme().background)
            .child(
                div()
                    .id("control-drag")
                    .flex_shrink_0()
                    .cursor_move()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.start_drag(event, window, cx)
                        }),
                    )
                    .child(
                        Icon::new(IconName::GripVertical).text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .w(px(8.))
                    .h(px(8.))
                    .rounded_full()
                    .bg(cx.theme().danger),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(1.))
                    .flex_shrink_0()
                    .child(
                        Label::new(clock(elapsed))
                            .text_xl()
                            .line_height(rems(1.75))
                            .font_family(cx.theme().mono_font_family.clone())
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        Label::new(tr!("Recording"))
                            .text_xs()
                            .text_color(cx.theme().muted_foreground),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap(px(3.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.))
                            .w_full()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        Label::new(tr!("Microphone")).text_xs().text_color(muted),
                                    )
                                    .child(
                                        Label::new(format!("{mic_percent}%"))
                                            .text_xs()
                                            .font_family(mono.clone())
                                            .text_color(muted),
                                    ),
                            )
                            .child(meter_bar(
                                "control-mic-level",
                                tr!("Microphone"),
                                mic,
                                mic_peak,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .v_flex()
                            .gap(px(2.))
                            .w_full()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        Label::new(tr!("System audio")).text_xs().text_color(muted),
                                    )
                                    .child(
                                        Label::new(format!("{system_percent}%"))
                                            .text_xs()
                                            .font_family(mono)
                                            .text_color(muted),
                                    ),
                            )
                            .child(meter_bar(
                                "control-system-level",
                                tr!("System audio"),
                                system,
                                system_peak,
                                cx,
                            )),
                    ),
            )
            .child(
                ghost_button("control-open")
                    .icon(IconName::Maximize2)
                    .label(tr!("Open"))
                    .tooltip(tr!("Open Tenca"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_main(cx))),
            )
            .child(
                Button::new("control-stop")
                    .danger()
                    .compact()
                    .icon(IconName::Square)
                    .label(tr!("Stop"))
                    .tooltip(tr!("Stop recording"))
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            );

        // Root's window border supplies the rounded frame and shadow on Linux
        // client-decorated windows; the Wayland layer-shell overlay is rootless,
        // so it draws its own movable card instead so it is not clipped or
        // double-framed.
        if self.overlay {
            let pos = Self::clamp_bar_position(self.bar_pos, window.viewport_size());
            div()
                .id("control-overlay")
                .relative()
                .size_full()
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.drag_move(event, window, cx)
                }))
                .capture_any_mouse_up(
                    cx.listener(|this, _: &MouseUpEvent, window, cx| this.finish_drag(window, cx)),
                )
                .child(
                    div()
                        .absolute()
                        .left(pos.x)
                        .top(pos.y)
                        .w(px(440.))
                        .h(px(76.))
                        .child(
                            bar.rounded(px(16.))
                                .border_1()
                                .border_color(cx.theme().border)
                                .overflow_hidden()
                                .shadow_sm(),
                        ),
                )
                .into_any_element()
        } else {
            bar.into_any_element()
        }
    }
}
