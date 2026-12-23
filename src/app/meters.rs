//! Isolated live audio-level state and meter rendering.

use crate::app::prelude::*;
use crate::app::views::meter_column;

const ATTACK_TAU: f32 = 0.045;
const RELEASE_TAU: f32 = 0.16;
const PEAK_HOLD: Duration = Duration::from_millis(600);
const PEAK_FALL_PER_SECOND: f32 = 0.9;
const UPDATE_INTERVAL: Duration = Duration::from_millis(30);

pub(crate) const MIC_SIGNAL_THRESHOLD: f32 = 0.004;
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

fn track_peak(
    peak: f32,
    level: f32,
    peak_at: &mut Instant,
    now: Instant,
    dt: f32,
) -> f32 {
    if level >= peak {
        *peak_at = now;
        level
    } else if now.duration_since(*peak_at) > PEAK_HOLD {
        (peak - PEAK_FALL_PER_SECOND * dt).max(level)
    } else {
        peak
    }
}

fn silence_condition(
    listening_since: Instant,
    last_loud: Instant,
    now: Instant,
) -> bool {
    now.duration_since(listening_since) >= MIC_SILENCE_AFTER
        && now.duration_since(last_loud) >= MIC_SILENCE_AFTER
}

/// Polls both audio channels at 30 fps and owns the smoothed/peak meter state.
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
    last_loud: Instant,
    mic_silent: bool,
    last_tick: Instant,
}

impl AudioMeters {
    pub(crate) fn new(handle: Handle, cx: &mut Context<Self>) -> Self {
        let now = Instant::now();
        cx.spawn(|this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let mut cx = cx.clone();
            async move {
                loop {
                    cx.background_executor().timer(UPDATE_INTERVAL).await;
                    if this
                        .update(&mut cx, |this, cx| {
                            this.tick();
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        })
        .detach();
        Self {
            handle,
            mic: 0.0,
            system: 0.0,
            mic_peak: 0.0,
            system_peak: 0.0,
            mic_peak_at: now,
            system_peak_at: now,
            listening_since: now,
            last_loud: now,
            mic_silent: false,
            last_tick: now,
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_tick)
            .as_secs_f32()
            .clamp(0.001, 0.2);
        self.last_tick = now;

        let raw_mic = self.handle.level().clamp(0.0, 1.0);
        let raw_system = self.handle.system_level().clamp(0.0, 1.0);
        if raw_mic >= MIC_SIGNAL_THRESHOLD {
            self.last_loud = now;
        }
        self.mic_silent = silence_condition(self.listening_since, self.last_loud, now);

        self.mic = smooth_level(self.mic, raw_mic, dt);
        self.system = smooth_level(self.system, raw_system, dt);
        self.mic_peak = track_peak(
            self.mic_peak,
            self.mic,
            &mut self.mic_peak_at,
            now,
            dt,
        );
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

impl Render for AudioMeters {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h_flex()
            .items_start()
            .gap_5()
            .flex_1()
            .min_w_0()
            .child(meter_column(
                "live-mic-level",
                "Microphone",
                self.mic,
                self.mic_peak,
                window,
                cx,
            ))
            .child(meter_column(
                "live-system-level",
                "System audio",
                self.system,
                self.system_peak,
                window,
                cx,
            ))
    }
}
