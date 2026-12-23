use super::*;

pub(super) struct Gate {
    pub(super) vad: webrtc_vad::Vad,
    pub(super) channel: usize,
    pub(super) rate: u32,
    pub(super) input_rate: u32,
    pub(super) base: f64,
    pub(super) pending: Vec<f32>,
    pub(super) speech: Vec<f32>,
    pub(super) pre: Vec<f32>,
    pub(super) speaking: bool,
    pub(super) voiced: usize,
    pub(super) quiet: usize,
    pub(super) start_sample: u64,
    pub(super) seen: u64,
}

impl Gate {
    #[cfg(test)]
    pub(super) fn new(channel: usize, rate: u32) -> Self {
        Self::new_at(channel, rate, 0.0)
    }

    pub(super) fn new_at(channel: usize, rate: u32, base: f64) -> Self {
        use webrtc_vad::{SampleRate, Vad, VadMode};
        let (sample_rate, gate_rate) = match rate {
            8_000 => (SampleRate::Rate8kHz, 8_000),
            16_000 => (SampleRate::Rate16kHz, 16_000),
            32_000 => (SampleRate::Rate32kHz, 32_000),
            48_000 => (SampleRate::Rate48kHz, 48_000),
            other => {
                eprintln!("{other} Hz input is resampled to 48 kHz for voice detection");
                (SampleRate::Rate48kHz, 48_000)
            }
        };
        Self {
            vad: Vad::new_with_rate_and_mode(sample_rate, VadMode::Aggressive),
            channel,
            rate: gate_rate,
            input_rate: rate,
            base,
            pending: Vec::new(),
            speech: Vec::new(),
            pre: Vec::new(),
            speaking: false,
            voiced: 0,
            quiet: 0,
            start_sample: 0,
            seen: 0,
        }
    }

    pub(super) fn frame_len(&self) -> usize {
        self.rate as usize * FRAME_MS as usize / 1000
    }

    pub(super) fn push(&mut self, samples: &[f32]) -> Vec<Segment> {
        if self.input_rate != self.rate {
            let converted = audio::resample_linear(samples, self.input_rate, self.rate);
            self.pending.extend_from_slice(&converted);
        } else {
            self.pending.extend_from_slice(samples);
        }
        let frame = self.frame_len();
        let mut done = Vec::new();
        while self.pending.len() >= frame {
            let chunk: Vec<f32> = self.pending.drain(..frame).collect();
            if let Some(segment) = self.frame(&chunk) {
                done.push(segment);
            }
        }
        done
    }

    pub(super) fn flush(&mut self) -> Option<Segment> {
        if !self.speaking {
            return None;
        }
        self.speaking = false;
        self.quiet = 0;
        self.pre.clear();
        if !self.pending.is_empty() {
            self.speech.append(&mut self.pending);
        }
        if self.voiced < 3 || self.speech.is_empty() {
            self.voiced = 0;
            self.speech.clear();
            return None;
        }
        self.voiced = 0;
        let samples = std::mem::take(&mut self.speech);
        Some(Segment {
            channel: self.channel,
            at: self.base + self.start_sample as f64 / self.rate as f64,
            samples,
            rate: self.rate,
        })
    }

    pub(super) fn frame(&mut self, chunk: &[f32]) -> Option<Segment> {
        let pcm: Vec<i16> = chunk
            .iter()
            .map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16)
            .collect();
        let voice = self.vad.is_voice_segment(&pcm).unwrap_or(false);
        self.seen += chunk.len() as u64;

        if !self.speaking {
            self.pre.extend_from_slice(chunk);
            let keep = PRE_FRAMES * self.frame_len();
            if self.pre.len() > keep {
                let cut = self.pre.len() - keep;
                self.pre.drain(..cut);
            }
            if voice {
                self.speaking = true;
                self.speech = std::mem::take(&mut self.pre);
                self.quiet = 0;
                self.voiced = 1;
                self.start_sample = self.seen.saturating_sub(self.speech.len() as u64);
            }
            return None;
        }

        self.speech.extend_from_slice(chunk);
        if voice {
            self.quiet = 0;
            self.voiced += 1;
        } else {
            self.quiet += 1;
        }

        let too_long = self.speech.len() >= self.rate as usize * MAX_SECS;
        if self.quiet < HANG_FRAMES && !too_long {
            return None;
        }

        let trim = if too_long {
            0
        } else {
            self.quiet * self.frame_len()
        };
        let keep = self.speech.len().saturating_sub(trim);
        self.speech.truncate(keep);
        let samples = std::mem::take(&mut self.speech);
        self.speaking = false;
        self.quiet = 0;
        self.pre.clear();
        if self.voiced < 3 {
            self.voiced = 0;
            return None;
        }
        self.voiced = 0;
        Some(Segment {
            channel: self.channel,
            at: self.base + self.start_sample as f64 / self.rate as f64,
            samples,
            rate: self.rate,
        })
    }
}
