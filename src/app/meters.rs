//! Isolated live audio-level state and meter rendering.

use crate::app::prelude::*;
use crate::app::views::{meter_curve, meter_percent};
use tenca::tr;

const ATTACK_TAU: f32 = 0.02;
const RELEASE_TAU: f32 = 0.08;
const PEAK_HOLD: Duration = Duration::from_millis(600);
const PEAK_FALL_PER_SECOND: f32 = 0.9;
const TARGET_METER_INTERVAL: Duration = Duration::from_micros(33_333);

pub(crate) const MIC_SILENCE_AFTER: Duration = Duration::from_secs(6);

pub(crate) fn smooth_level(previous: f32, raw: f32, dt: f32) -> f32 {
    let previous = previous.clamp(0.0, 1.0);
    let raw = raw.clamp(0.0, 1.0);
    let tau = if raw > previous {
        ATTACK_TAU
    } else {
        RELEASE_TAU
    };
    let alpha = 1.0 - (-dt.max(0.001) / tau).exp();
    (previous + (raw - previous) * alpha).clamp(0.0, 1.0)
}

fn track_peak(peak: f32, level: f32, peak_at: &mut Instant, now: Instant, dt: f32) -> f32 {
    if level >= peak {
        *peak_at = now;
        level
    } else if now.duration_since(*peak_at) > PEAK_HOLD {
        (peak - PEAK_FALL_PER_SECOND * dt).max(level)
    } else {
        peak
    }
}

fn silence_condition(heard_signal: bool, listening_for: Duration) -> bool {
    !heard_signal && listening_for >= MIC_SILENCE_AFTER
}

/// Polls both audio channels at roughly 30 fps and owns the smoothed/peak meter state.
/// Rendering this entity only repaints the meters, not the whole live view.
pub(crate) struct AudioMeters {
    handle: Handle,
    mic: f32,
    system: f32,
    mic_peak: f32,
    system_peak: f32,
    mic_peak_at: Instant,
    system_peak_at: Instant,
    listening_since: Instant,
    mic_silent: bool,
    last_tick: Instant,
}

impl AudioMeters {
    pub(crate) fn new(handle: Handle) -> Self {
        let now = Instant::now();
        Self {
            handle,
            mic: 0.0,
            system: 0.0,
            mic_peak: 0.0,
            system_peak: 0.0,
            mic_peak_at: now,
            system_peak_at: now,
            listening_since: now,
            mic_silent: false,
            last_tick: now,
        }
    }

    pub(crate) fn tick(&mut self, now: Instant) {
        let dt = now
            .duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.2);
        self.last_tick = now;

        let raw_mic = self.handle.level().clamp(0.0, 1.0);
        let raw_system = self.handle.system_level().clamp(0.0, 1.0);
        self.mic_silent = silence_condition(
            self.handle.heard_signal(),
            now.duration_since(self.listening_since),
        );

        self.mic = smooth_level(self.mic, raw_mic, dt);
        self.system = smooth_level(self.system, raw_system, dt);
        self.mic_peak = track_peak(self.mic_peak, self.mic, &mut self.mic_peak_at, now, dt);
        self.system_peak = track_peak(
            self.system_peak,
            self.system,
            &mut self.system_peak_at,
            now,
            dt,
        );
    }

    pub(crate) fn mic_level(&self) -> f32 {
        self.mic
    }

    pub(crate) fn system_level(&self) -> f32 {
        self.system
    }

    pub(crate) fn mic_peak(&self) -> f32 {
        self.mic_peak
    }

    pub(crate) fn system_peak(&self) -> f32 {
        self.system_peak
    }

    pub(crate) fn mic_silent(&self) -> bool {
        self.mic_silent
    }
}

pub(crate) fn meter_update_period(refresh: Option<Duration>) -> (Duration, Duration) {
    let refresh = refresh
        .filter(|interval| !interval.is_zero())
        .unwrap_or(TARGET_METER_INTERVAL);
    let frames = (TARGET_METER_INTERVAL.as_secs_f64() / refresh.as_secs_f64())
        .round()
        .max(1.0) as u32;
    let period = refresh.checked_mul(frames).unwrap_or(TARGET_METER_INTERVAL);
    (period, refresh / 2)
}

impl Render for AudioMeters {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = Theme::global(cx).is_dark();
        let muted = if dark {
            cx.theme().muted_foreground
        } else {
            cx.theme().accent
        };
        let track = if dark {
            cx.theme().background.opacity(0.35)
        } else {
            cx.theme().background.opacity(0.14)
        };
        let peak_color = if dark {
            cx.theme().foreground.opacity(0.55)
        } else {
            cx.theme().background.opacity(0.55)
        };
        let mic = if dark {
            cx.theme().primary
        } else {
            cx.theme().accent
        };
        let system = cx.theme().warning;
        div()
            .h_flex()
            .items_start()
            .gap_5()
            .flex_1()
            .min_w_0()
            .child(dark_meter_column(
                "live-mic-level",
                tr!("Microphone"),
                self.mic,
                self.mic_peak,
                muted,
                track,
                mic,
                peak_color,
                cx,
            ))
            .child(dark_meter_column(
                "live-system-level",
                tr!("System audio"),
                self.system,
                self.system_peak,
                muted,
                track,
                system,
                peak_color,
                cx,
            ))
    }
}

#[allow(clippy::too_many_arguments)]
fn dark_meter_column(
    id: &'static str,
    label: impl Into<SharedString>,
    level: f32,
    peak: f32,
    muted: gpui::Hsla,
    track: gpui::Hsla,
    fill: gpui::Hsla,
    peak_color: gpui::Hsla,
    cx: &mut App,
) -> Div {
    let label: SharedString = label.into();
    let level_curve = meter_curve(level);
    let peak_curve = meter_curve(peak);
    let percent = meter_percent(level);
    let mono = cx.theme().mono_font_family.clone();
    let mut bar = div()
        .id(format!("{id}-track"))
        .relative()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .role(gpui::Role::ProgressIndicator)
        .aria_label(tr!("{label} level", label = label))
        .aria_value(format!("{percent}%"))
        .child(
            div()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .bottom(px(0.))
                .w(relative(level_curve))
                .rounded_full()
                .bg(fill),
        );
    if peak_curve > level_curve + 0.02 {
        bar = bar.child(
            div()
                .absolute()
                .left(relative((peak_curve * 0.985).clamp(0.0, 0.985)))
                .top(px(0.))
                .bottom(px(0.))
                .w(px(2.))
                .bg(peak_color),
        );
    }
    div()
        .v_flex()
        .gap_1()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(Label::new(label.clone()).text_xs().text_color(muted))
                .child(
                    Label::new(format!("{percent}%"))
                        .text_xs()
                        .font_family(mono)
                        .text_color(muted),
                ),
        )
        .child(bar)
}

#[cfg(test)]
mod tests {
    use super::{meter_update_period, silence_condition, MIC_SILENCE_AFTER};
    use std::time::Duration;

    #[test]
    fn silence_warning_only_shows_before_any_input() {
        assert!(!silence_condition(false, Duration::from_secs(5)));
        assert!(silence_condition(false, MIC_SILENCE_AFTER));
        assert!(!silence_condition(true, MIC_SILENCE_AFTER));
        assert!(!silence_condition(true, Duration::from_secs(60)));
    }

    #[test]
    fn meter_updates_land_on_display_frame_multiples() {
        for hz in [60.0, 90.0, 120.0, 144.0, 240.0] {
            let refresh = Duration::from_secs_f64(1.0 / hz);
            let (period, tolerance) = meter_update_period(Some(refresh));
            assert_eq!(tolerance, refresh / 2);
            assert!(period >= refresh);
            assert_eq!(period.as_nanos() % refresh.as_nanos(), 0);
            assert!(period >= Duration::from_millis(30));
            assert!(period <= Duration::from_millis(35));
        }
    }
}
