use crate::app::prelude::*;
use crate::app::util::*;
use crate::app::views::*;
use crate::app::*;
use tenca::tr;

impl Tenca {
    pub(crate) fn meeting_audio_card(
        &mut self,
        path: &Path,
        audio_path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let active = self
            .playback
            .as_ref()
            .filter(|player| player.path() == audio_path);
        let duration = active
            .map(|player| player.duration())
            .unwrap_or_else(|| playback::duration(&audio_path));
        let finished = active.is_some_and(|player| player.finished());
        let progress = active
            .map(|player| {
                if player.finished() {
                    1.0
                } else {
                    player.progress()
                }
            })
            .unwrap_or(0.0);
        let paused = active.map(|player| player.is_paused()).unwrap_or(false);
        let (label, icon) = match active {
            Some(_) if finished => (tr!("Replay"), IconName::RotateCcw),
            Some(_) if paused => (tr!("Resume"), IconName::Play),
            Some(_) => (tr!("Pause"), IconName::Pause),
            None => (tr!("Play"), IconName::Play),
        };
        let play_path = path.to_path_buf();
        Some(
            card(cx)
                .p_4()
                .gap_3()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .child(icon_tile(IconName::AudioLines, cx))
                        .child(
                            div()
                                .v_flex()
                                .gap(px(2.))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    Label::new(tr!("Meeting audio"))
                                        .text_base()
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    Label::new(tr!("WAV, 16 kHz, {time}", time = clock(duration)))
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .child(
                            primary_outline_button("audio-toggle", cx)
                                .icon(icon)
                                .label(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_audio(&play_path, cx)
                                })),
                        )
                        .child(
                            Button::new("audio-delete")
                                .custom(danger_ghost(cx))
                                .compact()
                                .icon(IconName::Trash)
                                .label(tr!("Delete audio"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.stop_playback();
                                    this.confirm_delete = false;
                                    this.confirm_audio_delete = true;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_3()
                        .w_full()
                        .child({
                            let bar_bounds = self.audio_bar_bounds.clone();
                            let bar_path = path.to_path_buf();
                            let keys_path = path.to_path_buf();
                            let keys_audio = audio_path.to_path_buf();
                            let key_duration = duration.max(0.001);
                            let fraction = progress.clamp(0.0, 1.0);
                            let scrubber_focus = window
                                .use_keyed_state("audio-scrubber-focus", cx, |_, cx| {
                                    cx.focus_handle()
                                })
                                .read(cx)
                                .clone();
                            div()
                                .id("audio-scrubber")
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .py(px(5.))
                                .rounded_full()
                                .cursor_pointer()
                                .track_focus(&scrubber_focus)
                                .tab_index(0)
                                .role(gpui::Role::Slider)
                                .aria_label(tr!("Meeting audio position"))
                                .aria_value(tr!(
                                    "{position} of {duration}",
                                    position = clock(fraction as f64 * duration),
                                    duration = clock(duration)
                                ))
                                .focus_visible(|style| style.bg(cx.theme().muted.opacity(0.45)))
                                .on_key_down(cx.listener(
                                    move |this, event: &KeyDownEvent, _, cx| {
                                        let key = event.keystroke.key.as_str();
                                        let current = this
                                            .playback
                                            .as_ref()
                                            .filter(|player| player.path() == keys_audio.as_path())
                                            .map(|player| player.progress() as f64)
                                            .unwrap_or(0.0);
                                        let next = match key {
                                            "left" => current - 5.0 / key_duration,
                                            "right" => current + 5.0 / key_duration,
                                            "home" => 0.0,
                                            "end" => 1.0,
                                            _ => return,
                                        };
                                        cx.stop_propagation();
                                        this.seek_audio(
                                            &keys_path,
                                            next.clamp(0.0, 1.0) as f32,
                                            cx,
                                        );
                                    },
                                ))
                                .hover(|style| style.bg(cx.theme().muted.opacity(0.45)))
                                .on_prepaint(move |bounds, _, _| bar_bounds.set(bounds))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                        let bounds = this.audio_bar_bounds.get();
                                        let width = bounds.size.width;
                                        if width > px(0.) {
                                            let offset = (event.position.x - bounds.left())
                                                .clamp(px(0.), width);
                                            this.seek_audio(&bar_path, offset / width, cx);
                                        }
                                    }),
                                )
                                .child(progress_bar(
                                    "audio-progress",
                                    tr!("Meeting audio progress"),
                                    fraction,
                                    false,
                                    cx,
                                ))
                                .child(
                                    div()
                                        .absolute()
                                        .top(px(2.))
                                        .left(relative(fraction))
                                        .ml(px(-6.))
                                        .size(px(12.))
                                        .rounded_full()
                                        .bg(cx.theme().background)
                                        .border_2()
                                        .border_color(cx.theme().primary)
                                        .shadow_sm(),
                                )
                        })
                        .child(
                            Label::new(format!(
                                "{} / {}",
                                clock(progress as f64 * duration),
                                clock(duration)
                            ))
                            .text_xs()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(cx.theme().muted_foreground),
                        ),
                ),
        )
    }
}
