use super::*;

const ECHO_RATE: u32 = 1_000;
const ECHO_MAX_LAG_MS: usize = 1_000;
const ECHO_HISTORY_MS: usize = 45_000;

/// Recent system audio at 1 kHz, used to recognize loudspeaker echo in the
/// microphone channel even when speech recognition returns different text.
pub(super) struct EchoHistory {
    samples: Vec<f32>,
    base: i64,
}

impl EchoHistory {
    pub(super) fn new() -> Self {
        Self {
            samples: Vec::new(),
            base: 0,
        }
    }

    pub(super) fn append(&mut self, at: f64, chunk: &[f32], rate: u32) {
        if chunk.is_empty() {
            return;
        }
        let mono = audio::resample_linear(chunk, rate, ECHO_RATE);
        let start = (at * ECHO_RATE as f64).round() as i64;
        if self.samples.is_empty() {
            self.base = start;
        } else {
            let end = self.base + self.samples.len() as i64;
            if start > end {
                let gap = (start - end).min(ECHO_HISTORY_MS as i64) as usize;
                self.samples.resize(self.samples.len() + gap, 0.0);
            } else if start < end {
                let offset = (start - self.base).max(0) as usize;
                if offset < self.samples.len() {
                    self.samples.truncate(offset);
                } else {
                    self.base = start;
                    self.samples.clear();
                }
            }
        }
        self.samples.extend_from_slice(&mono);
        if self.samples.len() > ECHO_HISTORY_MS {
            let cut = self.samples.len() - ECHO_HISTORY_MS;
            self.samples.drain(..cut);
            self.base += cut as i64;
        }
    }

    pub(super) fn slice(&self, start_secs: f64, len: usize) -> Vec<f32> {
        let start = (start_secs * ECHO_RATE as f64).round() as i64;
        let relative = start - self.base;
        let mut out = vec![0.0; len];
        for (index, value) in out.iter_mut().enumerate() {
            let source = relative + index as i64;
            if source >= 0 {
                if let Some(sample) = self.samples.get(source as usize) {
                    *value = *sample;
                }
            }
        }
        out
    }
}

pub(super) fn envelope(samples: &[f32]) -> Vec<f32> {
    samples
        .chunks(20)
        .map(|chunk| {
            (chunk.iter().map(|sample| sample * sample).sum::<f32>() / chunk.len() as f32)
                .sqrt()
        })
        .collect()
}

pub(super) fn envelope_correlation(mic: &[f32], sys: &[f32]) -> f64 {
    let mic_env = envelope(mic);
    let sys_env = envelope(sys);
    if mic_env.len() < 20 || sys_env.len() < mic_env.len() {
        return 0.0;
    }
    let len = mic_env.len();
    let mic_mean = mic_env.iter().sum::<f32>() as f64 / len as f64;
    let mut mic_var = 0.0f64;
    for value in &mic_env {
        let centered = *value as f64 - mic_mean;
        mic_var += centered * centered;
    }
    if mic_var < 1e-12 {
        return 0.0;
    }
    let mut best = 0.0f64;
    for shift in 0..=(sys_env.len() - len) {
        let window = &sys_env[shift..shift + len];
        let sys_mean = window.iter().sum::<f32>() as f64 / len as f64;
        let mut dot = 0.0f64;
        let mut sys_var = 0.0f64;
        for (index, value) in window.iter().enumerate() {
            let own = mic_env[index] as f64 - mic_mean;
            let other = *value as f64 - sys_mean;
            dot += own * other;
            sys_var += other * other;
        }
        if sys_var > 1e-12 {
            best = best.max(dot / (mic_var * sys_var).sqrt());
        }
    }
    best
}

/// Correlates a microphone utterance with recent system audio at speaker
/// latencies. A strong match means the microphone is hearing the speakers.
pub(super) fn echo_scores(segment: &Segment, history: &EchoHistory) -> (f64, f64) {
    if history.samples.is_empty() || segment.samples.len() < segment.rate as usize / 4 {
        return (0.0, 0.0);
    }
    let mic = audio::resample_linear(&segment.samples, segment.rate, ECHO_RATE);
    let frames = mic.len();
    if frames < 250 {
        return (0.0, 0.0);
    }
    let sys = history.slice(
        segment.at - ECHO_MAX_LAG_MS as f64 / ECHO_RATE as f64,
        frames + ECHO_MAX_LAG_MS,
    );
    let mic_energy: f64 = mic.iter().map(|sample| (*sample as f64).powi(2)).sum();
    if (mic_energy / frames as f64).sqrt() < 0.002 {
        return (0.0, 0.0);
    }
    let envelope = envelope_correlation(&mic, &sys);

    let correlate = |delay: usize| -> f64 {
        let offset = ECHO_MAX_LAG_MS - delay;
        let mut dot = 0.0f64;
        let mut mic_sum = 0.0f64;
        let mut sys_sum = 0.0f64;
        for (index, sample) in mic.iter().enumerate() {
            let own = *sample as f64;
            let other = sys[index + offset] as f64;
            dot += own * other;
            mic_sum += own * own;
            sys_sum += other * other;
        }
        if sys_sum <= 0.0 || mic_sum <= 0.0 {
            0.0
        } else {
            dot / (mic_sum * sys_sum).sqrt()
        }
    };

    let mut best = 0.0f64;
    let mut best_delay = 0usize;
    for delay in (0..=ECHO_MAX_LAG_MS).step_by(4) {
        let score = correlate(delay);
        if score > best {
            best = score;
            best_delay = delay;
        }
    }
    let low = best_delay.saturating_sub(4);
    let high = (best_delay + 4).min(ECHO_MAX_LAG_MS);
    for delay in low..=high {
        best = best.max(correlate(delay));
    }
    (best, envelope)
}

pub(super) fn looks_like_echo(segment: &Segment, history: &EchoHistory) -> bool {
    let (waveform, envelope) = echo_scores(segment, history);
    waveform >= 0.22 || (envelope >= 0.62 && segment.samples.len() >= segment.rate as usize)
}
