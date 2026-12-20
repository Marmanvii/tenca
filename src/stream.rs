//! Long-running capture. Each channel passes through a VAD gate, and every
//! finished utterance is transcribed and reported on the returned channel.

use crate::config::RemoteConfig;
use crate::errors;
use std::collections::HashMap;
use crate::{audio, bridge, remote, system};
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const FRAME_MS: u32 = 30;
const HANG_FRAMES: usize = 16;
const PRE_FRAMES: usize = 6;
const MAX_SECS: usize = 30;

enum SystemEvent {
    Ready { sink: system::SampleSink, rate: u32 },
    Stopped,
}

fn gap_silence_count(mic_samples: usize, mic_rate: u32, sys_rate: u32) -> usize {
    if mic_samples == 0 || mic_rate == 0 {
        return 0;
    }
    (mic_samples as f64 * sys_rate as f64 / mic_rate as f64).round() as usize
}

const ECHO_RATE: u32 = 1_000;
const ECHO_MAX_LAG_MS: usize = 1_000;
const ECHO_HISTORY_MS: usize = 45_000;

/// Recent system audio at 1 kHz, used to recognize loudspeaker echo in the
/// microphone channel even when speech recognition returns different text.
struct EchoHistory {
    samples: Vec<f32>,
    base: i64,
}

impl EchoHistory {
    fn new() -> Self {
        Self {
            samples: Vec::new(),
            base: 0,
        }
    }

    fn append(&mut self, at: f64, chunk: &[f32], rate: u32) {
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

    fn slice(&self, start_secs: f64, len: usize) -> Vec<f32> {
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

fn envelope(samples: &[f32]) -> Vec<f32> {
    samples
        .chunks(20)
        .map(|chunk| {
            (chunk.iter().map(|sample| sample * sample).sum::<f32>() / chunk.len() as f32)
                .sqrt()
        })
        .collect()
}

fn envelope_correlation(mic: &[f32], sys: &[f32]) -> f64 {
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
fn echo_scores(segment: &Segment, history: &EchoHistory) -> (f64, f64) {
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

fn looks_like_echo(segment: &Segment, history: &EchoHistory) -> bool {
    let (waveform, envelope) = echo_scores(segment, history);
    waveform >= 0.22 || (envelope >= 0.62 && segment.samples.len() >= segment.rate as usize)
}

#[derive(Debug)]
pub struct Line {
    pub channel: usize,
    pub at: f64,
    pub speaker: Option<usize>,
    pub text: String,
}

pub struct Segment {
    channel: usize,
    at: f64,
    samples: Vec<f32>,
    rate: u32,
}

fn write_frames(
    writer: &mut hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    mic: &[f32],
    sys: &[f32],
) -> Result<()> {
    for index in 0..mic.len().max(sys.len()) {
        let left = mic.get(index).copied().unwrap_or(0.0).clamp(-1.0, 1.0);
        let right = sys.get(index).copied().unwrap_or(0.0).clamp(-1.0, 1.0);
        writer.write_sample((left * 32767.0) as i16)?;
        writer.write_sample((right * 32767.0) as i16)?;
    }
    Ok(())
}

struct Recorder {
    writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    mic: Option<audio::StreamResampler>,
    sys: Option<audio::StreamResampler>,
    mic_pending: Vec<f32>,
    sys_pending: Vec<f32>,
}

impl Recorder {
    fn create(path: &Path) -> Result<Self> {
        let writer = hound::WavWriter::create(
            path,
            hound::WavSpec {
                channels: 2,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .map_err(|err| match err {
            hound::Error::IoError(io) => anyhow!(
                "Couldn't create the meeting recording at {}: {}.",
                path.display(),
                errors::io_problem(&io)
            ),
            other => anyhow!(
                "Couldn't create the meeting recording at {}: {other}.",
                path.display()
            ),
        })?;
        Ok(Self {
            writer,
            mic: None,
            sys: None,
            mic_pending: Vec::new(),
            sys_pending: Vec::new(),
        })
    }

    fn set_rates(&mut self, mic: u32, sys: u32) {
        self.mic = Some(audio::StreamResampler::new(mic, 16_000));
        self.sys = Some(audio::StreamResampler::new(sys, 16_000));
    }

    fn set_sys_rate(&mut self, rate: u32) {
        self.sys = Some(audio::StreamResampler::new(rate, 16_000));
    }

    fn push(&mut self, mic: &[f32], sys: &[f32]) -> Result<()> {
        let (Some(mic_rs), Some(sys_rs)) = (self.mic.as_mut(), self.sys.as_mut()) else {
            return Ok(());
        };
        self.mic_pending.extend(mic_rs.push(mic));
        self.sys_pending.extend(sys_rs.push(sys));
        let frames = self.mic_pending.len().min(self.sys_pending.len());
        write_frames(
            &mut self.writer,
            &self.mic_pending[..frames],
            &self.sys_pending[..frames],
        )?;
        self.mic_pending.drain(..frames);
        self.sys_pending.drain(..frames);
        Ok(())
    }

    fn flush_pending(&mut self) -> Result<()> {
        let frames = self.mic_pending.len().max(self.sys_pending.len());
        if frames == 0 {
            return Ok(());
        }
        write_frames(&mut self.writer, &self.mic_pending, &self.sys_pending)?;
        self.mic_pending.clear();
        self.sys_pending.clear();
        Ok(())
    }

    fn finish(mut self) -> Result<()> {
        self.flush_pending()?;
        self.writer.finalize()?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Handle {
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    level: Arc<AtomicU32>,
    done: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
    inflight: Arc<AtomicUsize>,
    echo_ranges: Arc<Mutex<Vec<(f64, f64)>>>,
    error: Arc<Mutex<Option<String>>>,
}

impl Handle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(1);
        while !self.done.load(Ordering::SeqCst) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn has_work(&self) -> bool {
        self.pending.load(Ordering::SeqCst) > 0 || self.inflight.load(Ordering::SeqCst) > 0
    }

    pub fn line_consumed(&self) {
        self.inflight.fetch_sub(1, Ordering::SeqCst);
    }

    /// Peak of the last microphone chunk, 0.0 to 1.0.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// Time ranges where the microphone picked up speaker echo.
    pub fn echo_ranges(&self) -> Vec<(f64, f64)> {
        self.echo_ranges
            .lock()
            .map(|ranges| ranges.clone())
            .unwrap_or_default()
    }

    pub fn set_error(&self, message: String) {
        if let Ok(mut error) = self.error.lock() {
            *error = Some(message);
        }
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|error| error.clone())
    }
}

struct Gate {
    vad: webrtc_vad::Vad,
    channel: usize,
    rate: u32,
    input_rate: u32,
    base: f64,
    pending: Vec<f32>,
    speech: Vec<f32>,
    pre: Vec<f32>,
    speaking: bool,
    voiced: usize,
    quiet: usize,
    start_sample: u64,
    seen: u64,
}

impl Gate {
    #[cfg(test)]
    fn new(channel: usize, rate: u32) -> Self {
        Self::new_at(channel, rate, 0.0)
    }

    fn new_at(channel: usize, rate: u32, base: f64) -> Self {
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

    fn frame_len(&self) -> usize {
        self.rate as usize * FRAME_MS as usize / 1000
    }

    fn push(&mut self, samples: &[f32]) -> Vec<Segment> {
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

    fn flush(&mut self) -> Option<Segment> {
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

    fn frame(&mut self, chunk: &[f32]) -> Option<Segment> {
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

pub fn start(base: String) -> Result<(Handle, Receiver<Line>)> {
    start_with_audio(base, None, None, String::new(), true)
}

pub fn start_with_audio(
    base: String,
    remote_config: Option<RemoteConfig>,
    audio_path: Option<PathBuf>,
    session_id: String,
    streaming: bool,
) -> Result<(Handle, Receiver<Line>)> {
    let echo_ranges = Arc::new(Mutex::new(Vec::<(f64, f64)>::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    let level = Arc::new(AtomicU32::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let pending = Arc::new(AtomicUsize::new(0));
    let inflight = Arc::new(AtomicUsize::new(0));
    let mic_sink: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let mic_rate = Arc::new(Mutex::new(None::<u32>));
    let recorder = match audio_path {
        Some(path) => Some(Recorder::create(&path)?),
        None => None,
    };

    {
        let sink = mic_sink.clone();
        let stop = stop.clone();
        let rate = mic_rate.clone();
        thread::spawn(move || match audio::open_mic(sink) {
            Ok((mic, captured_rate)) => {
                *rate.lock().unwrap() = Some(captured_rate);
                if mic.play().is_err() {
                    return;
                }
                while !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(100));
                }
                drop(mic);
            }
            Err(err) => eprintln!("mic: {err:#}"),
        });
    }

    let (sys_events_tx, sys_events_rx) = mpsc::channel::<SystemEvent>();
    {
        let stop = stop.clone();
        thread::spawn(move || run_system_capture(stop, sys_events_tx));
    }

    let (work_tx, work_rx) = mpsc::sync_channel::<Segment>(16);
    let (line_tx, line_rx) = mpsc::channel::<Line>();

    let started = Instant::now();
    {
        let ctx = CaptureLoop {
            stop: stop.clone(),
            level: level.clone(),
            done: done.clone(),
            pending: pending.clone(),
            mic_sink: mic_sink.clone(),
            mic_rate: mic_rate.clone(),
            sys_events: sys_events_rx,
            work_tx,
            recorder,
            started,
            streaming,
            echo_ranges: echo_ranges.clone(),
        };
        thread::spawn(move || run_capture_loop(ctx));
    }

    if streaming {
        let cancel = cancel.clone();
        let pending = pending.clone();
        let inflight = inflight.clone();
        thread::spawn(move || {
            let mut held: Option<(Line, Instant)> = None;
            let mut emitted: Vec<(usize, f64, String)> = Vec::new();
            let mut speaker_ids: HashMap<usize, usize> = HashMap::new();
            let mut next_speaker = 1usize;
            loop {
                if cancel.load(Ordering::SeqCst) {
                    if let Some((line, _)) = held.take() {
                        send_line(line, &mut emitted, &line_tx, &inflight);
                        pending.fetch_sub(1, Ordering::SeqCst);
                    }
                    break;
                }
                match work_rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(segment) => {
                        let seconds = segment.samples.len() as f32 / segment.rate as f32;
                        let rms = (segment
                            .samples
                            .iter()
                            .map(|s| s * s)
                            .sum::<f32>()
                            / segment.samples.len().max(1) as f32)
                            .sqrt();
                        if seconds < 0.3 || rms < 0.005 {
                            pending.fetch_sub(1, Ordering::SeqCst);
                            continue;
                        }
                        let recording = audio::Recording {
                            samples: segment.samples,
                            rate: segment.rate,
                        };
                        let Ok(wav) = audio::wav_16k(&recording) else {
                            pending.fetch_sub(1, Ordering::SeqCst);
                            continue;
                        };
                        let result: Result<Vec<(Option<usize>, f64, String)>> =
                            if segment.channel == 1 && remote_config.is_none() {
                                bridge::transcribe_rich(
                                    &wav,
                                    &base,
                                    Duration::from_secs(300),
                                    Some(session_id.as_str()),
                                    true,
                                )
                                .map(|transcript| {
                                    if transcript.pieces.iter().any(|piece| piece.speaker.is_some()) {
                                        transcript
                                            .pieces
                                            .into_iter()
                                            .filter_map(|piece| {
                                                let text = piece.text.trim().to_string();
                                                if text.is_empty() {
                                                    return None;
                                                }
                                                let start = if piece.start.is_finite() {
                                                    piece.start.max(0.0)
                                                } else {
                                                    0.0
                                                };
                                                Some((piece.speaker, segment.at + start, text))
                                            })
                                            .collect()
                                    } else if transcript.text.trim().is_empty() {
                                        Vec::new()
                                    } else {
                                        vec![(None, segment.at, transcript.text.trim().to_string())]
                                    }
                                })
                            } else {
                                let text = match &remote_config {
                                    Some(settings) => remote::transcribe(&wav, &base, settings),
                                    None => bridge::transcribe(&wav, &base),
                                };
                                text.map(|text| {
                                    if text.trim().is_empty() {
                                        Vec::new()
                                    } else {
                                        vec![(None, segment.at, text.trim().to_string())]
                                    }
                                })
                            };
                        if cancel.load(Ordering::SeqCst) {
                            pending.fetch_sub(1, Ordering::SeqCst);
                            if let Some((line, _)) = held.take() {
                                send_line(line, &mut emitted, &line_tx, &inflight);
                                pending.fetch_sub(1, Ordering::SeqCst);
                            }
                            break;
                        }
                        match result {
                            Ok(pieces) if !pieces.is_empty() => {
                                if segment.channel == 1 {
                                    for (raw_speaker, at, text) in pieces {
                                        let speaker = raw_speaker.map(|raw| {
                                            *speaker_ids.entry(raw).or_insert_with(|| {
                                                let assigned = next_speaker;
                                                next_speaker += 1;
                                                assigned
                                            })
                                        });
                                        let line = Line {
                                            channel: 1,
                                            at,
                                            speaker,
                                            text,
                                        };
                                        send_line(line, &mut emitted, &line_tx, &inflight);
                                    }
                                    pending.fetch_sub(1, Ordering::SeqCst);
                                } else {
                                    let (_, _, text) = pieces.into_iter().next().unwrap();
                                    if let Some((old, _)) = held.take() {
                                        send_line(old, &mut emitted, &line_tx, &inflight);
                                        pending.fetch_sub(1, Ordering::SeqCst);
                                    }
                                    held = Some((
                                        Line {
                                            channel: 0,
                                            at: segment.at,
                                            speaker: None,
                                            text,
                                        },
                                        Instant::now(),
                                    ));
                                }
                            }
                            Ok(_) => {
                                pending.fetch_sub(1, Ordering::SeqCst);
                            }
                            Err(err) => {
                                pending.fetch_sub(1, Ordering::SeqCst);
                                eprintln!("bridge: {err:#}");
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        if let Some((line, _)) = held.take() {
                            send_line(line, &mut emitted, &line_tx, &inflight);
                            pending.fetch_sub(1, Ordering::SeqCst);
                        }
                        break;
                    }
                }

                let held_due = held
                    .as_ref()
                    .map(|(_, seen)| seen.elapsed() >= Duration::from_millis(2000))
                    .unwrap_or(false);
                if held_due {
                    let (line, _) = held.take().unwrap();
                    send_line(line, &mut emitted, &line_tx, &inflight);
                    pending.fetch_sub(1, Ordering::SeqCst);
                }
            }
        });
    } else {
        drop(work_rx);
        drop(line_tx);
    }

    Ok((
        Handle {
            stop,
            cancel,
            level,
            done,
            pending,
            inflight,
            echo_ranges,
            error: Arc::new(Mutex::new(None)),
        },
        line_rx,
    ))
}

/// Transcribes a finished stereo recording after the meeting has stopped.
pub fn start_batch(
    base: String,
    remote_config: Option<RemoteConfig>,
    audio_path: PathBuf,
    session_id: String,
    echo_ranges: Vec<(f64, f64)>,
) -> Result<(Handle, Receiver<Line>)> {
    let cancel = Arc::new(AtomicBool::new(false));
    let (line_tx, line_rx) = mpsc::channel::<Line>();
    let handle = Handle {
        stop: Arc::new(AtomicBool::new(true)),
        cancel: cancel.clone(),
        level: Arc::new(AtomicU32::new(0)),
        done: Arc::new(AtomicBool::new(true)),
        pending: Arc::new(AtomicUsize::new(0)),
        inflight: Arc::new(AtomicUsize::new(0)),
        echo_ranges: Arc::new(Mutex::new(Vec::new())),
        error: Arc::new(Mutex::new(None)),
    };
    let inflight = handle.inflight.clone();
    let error = handle.error.clone();
    thread::spawn(move || {
        match batch_lines(
            &audio_path,
            &base,
            remote_config.as_ref(),
            &session_id,
            &echo_ranges,
        ) {
            Ok(lines) => {
                for line in lines {
                    if cancel.load(Ordering::SeqCst) {
                        break;
                    }
                    inflight.fetch_add(1, Ordering::SeqCst);
                    if line_tx.send(line).is_err() {
                        inflight.fetch_sub(1, Ordering::SeqCst);
                        break;
                    }
                }
            }
            Err(err) => {
                eprintln!("batch: {err:#}");
                let message = format!("{err}");
                if let Ok(mut error) = error.lock() {
                    *error = Some(message);
                }
            }
        }
    });
    Ok((handle, line_rx))
}

fn batch_lines(
    audio_path: &Path,
    base: &str,
    remote_config: Option<&RemoteConfig>,
    session_id: &str,
    echo_ranges: &[(f64, f64)],
) -> Result<Vec<Line>> {
    let (mic, sys) = audio::read_stereo(audio_path)?;
    let mut lines = Vec::new();
    let mut speaker_ids: HashMap<usize, usize> = HashMap::new();
    let mut next_speaker = 1usize;
    for (channel, recording) in [(0usize, mic), (1usize, sys)] {
        if recording.samples.is_empty() {
            continue;
        }
        let wav = audio::wav_16k(&recording)?;
        let transcript = match remote_config {
            Some(settings) => remote::transcribe_rich(&wav, base, settings, channel == 1)?,
            None => bridge::transcribe_rich(
                &wav,
                base,
                Duration::from_secs(45 * 60),
                Some(session_id),
                channel == 1,
            )?,
        };
        let mut pieces = transcript.pieces;
        if pieces.is_empty() && !transcript.text.trim().is_empty() {
            pieces.push(bridge::Piece {
                start: 0.0,
                end: 0.0,
                speaker: None,
                text: transcript.text.trim().to_string(),
            });
        }
        for piece in pieces {
            let text = piece.text.trim();
            if text.is_empty() {
                continue;
            }
            let at = if piece.start.is_finite() {
                piece.start.max(0.0)
            } else {
                0.0
            };
            let end = if piece.end.is_finite() {
                piece.end.max(at)
            } else {
                at
            };
            if channel == 0
                && echo_ranges
                    .iter()
                    .any(|(start, stop)| at < stop + 0.25 && end > start - 0.25)
            {
                continue;
            }
            let speaker = if channel == 1 {
                piece.speaker.map(|raw| {
                    *speaker_ids.entry(raw).or_insert_with(|| {
                        let assigned = next_speaker;
                        next_speaker += 1;
                        assigned
                    })
                })
            } else {
                None
            };
            lines.push(Line {
                channel,
                at,
                speaker,
                text: text.to_string(),
            });
        }
    }
    let system: Vec<(f64, String)> = lines
        .iter()
        .filter(|line| line.channel == 1)
        .map(|line| (line.at, line.text.clone()))
        .collect();
    lines.retain(|line| {
        !(line.channel == 0
            && system
                .iter()
                .any(|(at, text)| (at - line.at).abs() < 4.0 && same_speech(text, &line.text)))
    });
    lines.sort_by(|left, right| {
        left.at
            .total_cmp(&right.at)
            .then(left.channel.cmp(&right.channel))
    });
    Ok(lines)
}

struct CaptureLoop {
    stop: Arc<AtomicBool>,
    level: Arc<AtomicU32>,
    done: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
    mic_sink: Arc<Mutex<Vec<f32>>>,
    mic_rate: Arc<Mutex<Option<u32>>>,
    sys_events: Receiver<SystemEvent>,
    work_tx: mpsc::SyncSender<Segment>,
    recorder: Option<Recorder>,
    started: Instant,
    streaming: bool,
    echo_ranges: Arc<Mutex<Vec<(f64, f64)>>>,
}

fn run_capture_loop(ctx: CaptureLoop) {
    let CaptureLoop {
        stop,
        level,
        done,
        pending,
        mic_sink,
        mic_rate,
        sys_events,
        work_tx,
        recorder,
        started,
        streaming,
        echo_ranges,
    } = ctx;

    let mut initialized = false;
    let mut mic_gate: Option<Gate> = None;
    let mut sys_gate: Option<Gate> = None;
    let mut sys_sink: Option<system::SampleSink> = None;
    let mut sys_rate: Option<u32> = None;
    let mut mic_rate_value: Option<u32> = None;
    let mut recorder = recorder;
    let mut echo_history = EchoHistory::new();
    loop {
        let stopping = stop.load(Ordering::SeqCst);
        if mic_rate_value.is_none() {
            mic_rate_value = *mic_rate.lock().unwrap();
        }

        while let Ok(event) = sys_events.try_recv() {
            match event {
                SystemEvent::Stopped => {
                    let mut tail_segments = Vec::new();
                    let mut tail_for_recorder = Vec::new();
                    if let (Some(gate), Some(sink)) =
                        (sys_gate.as_mut(), sys_sink.as_ref())
                    {
                        let tail = sink.take();
                        if !tail.is_empty() {
                            tail_segments = gate.push(&tail);
                            tail_for_recorder = tail;
                        }
                    }
                    if let Some(gate) = sys_gate.as_mut() {
                        if let Some(segment) = gate.flush() {
                            tail_segments.push(segment);
                        }
                    }
                    if streaming {
                        for segment in tail_segments {
                            enqueue(&work_tx, &pending, segment);
                        }
                    }
                    if initialized {
                        if let Some(recorder) = recorder.as_mut() {
                            if !tail_for_recorder.is_empty() {
                                if let Err(err) =
                                    recorder.push(&[], &tail_for_recorder)
                                {
                                    eprintln!("audio: {err:#}");
                                }
                            }
                            if let Err(err) = recorder.flush_pending() {
                                eprintln!("audio: {err:#}");
                            }
                        }
                    }
                    sys_gate = None;
                    sys_sink = None;
                }
                SystemEvent::Ready { sink, rate } => {
                    if let Some(gate) = sys_gate.as_mut() {
                        if let Some(segment) = gate.flush() {
                            if streaming {
                                enqueue(&work_tx, &pending, segment);
                            }
                        }
                    }
                    sys_sink = Some(sink);
                    sys_rate = Some(rate);
                    if initialized {
                        let base = started.elapsed().as_secs_f64();
                        sys_gate = Some(Gate::new_at(1, rate, base));
                        if let Some(recorder) = recorder.as_mut() {
                            if let Err(err) = recorder.flush_pending() {
                                eprintln!("audio: {err:#}");
                            }
                            recorder.set_sys_rate(rate);
                        }
                    } else {
                        sys_gate = None;
                    }
                }
            }
        }

        if !initialized {
            if let (Some(mic), Some(sys)) = (mic_rate_value, sys_rate) {
                if sys_sink.is_some() {
                    let base = started.elapsed().as_secs_f64();
                    mic_gate = Some(Gate::new_at(0, mic, base));
                    sys_gate = Some(Gate::new_at(1, sys, base));
                    if let Some(recorder) = recorder.as_mut() {
                        recorder.set_rates(mic, sys);
                    }
                    initialized = true;
                }
            }
        }

        if initialized {
            let mic_chunk = std::mem::take(&mut *mic_sink.lock().unwrap());
            let peak = mic_chunk
                .iter()
                .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
            level.store(peak.to_bits(), Ordering::Relaxed);
            let mine = mic_gate.as_mut().expect("mic gate");
            let mut mic_segments = mine.push(&mic_chunk);
            let mut sys_segments = Vec::new();
            let mut sys_chunk = Vec::new();
            if let (Some(gate), Some(sink)) = (sys_gate.as_mut(), sys_sink.as_ref()) {
                sys_chunk = sink.take();
                let chunk_start = gate.base + gate.seen as f64 / gate.rate as f64;
                sys_segments = gate.push(&sys_chunk);
                if let Some(rate) = sys_rate {
                    echo_history.append(chunk_start, &sys_chunk, rate);
                }
            } else if let (Some(mic), Some(sys)) = (mic_rate_value, sys_rate) {
                // Keep the recorder on the microphone clock while the
                // system stream restarts.
                let count = gap_silence_count(mic_chunk.len(), mic, sys);
                sys_chunk = vec![0.0; count];
            }
            if stopping {
                if let Some(segment) = mine.flush() {
                    mic_segments.push(segment);
                }
                if let Some(segment) = sys_gate.as_mut().and_then(|gate| gate.flush())
                {
                    sys_segments.push(segment);
                }
            }
            for segment in mic_segments {
                if looks_like_echo(&segment, &echo_history) {
                    let end = segment.at
                        + segment.samples.len() as f64 / segment.rate as f64;
                    if let Ok(mut ranges) = echo_ranges.lock() {
                        ranges.push((segment.at, end));
                    }
                    continue;
                }
                if streaming {
                    enqueue(&work_tx, &pending, segment);
                }
            }
            if streaming {
                for segment in sys_segments {
                    enqueue(&work_tx, &pending, segment);
                }
            }
            if let Some(recorder) = recorder.as_mut() {
                if let Err(err) = recorder.push(&mic_chunk, &sys_chunk) {
                    eprintln!("audio: {err:#}");
                }
            }
        }
        if stopping {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    if let Some(recorder) = recorder {
        if let Err(err) = recorder.finish() {
            eprintln!("audio: {err:#}");
        }
    }
    done.store(true, Ordering::SeqCst);}

fn run_system_capture(stop: Arc<AtomicBool>, events: Sender<SystemEvent>) {
    let mut stream: Option<system::Stream> = None;
    let mut retry_at = Instant::now();
    let mut next_poll = Instant::now();
    let mut last_error = String::new();
    loop {
        if stop.load(Ordering::SeqCst) {
            if let Some(stream) = stream.take() {
                stream.stop();
            }
            break;
        }
        if stream.is_none() {
            if Instant::now() >= retry_at {
                let sink = system::SampleSink::new();
                match system::start(sink.clone()) {
                    Ok(opened) => {
                        if stop.load(Ordering::SeqCst) {
                            opened.stop();
                            break;
                        }
                        last_error.clear();
                        let rate = opened.rate;
                        stream = Some(opened);
                        next_poll = Instant::now() + Duration::from_millis(250);
                        if events.send(SystemEvent::Ready { sink, rate }).is_err() {
                            if let Some(stream) = stream.take() {
                                stream.stop();
                            }
                            break;
                        }
                    }
                    Err(err) => {
                        let message = format!("{err:#}");
                        if message != last_error {
                            eprintln!("system audio: {message}");
                            last_error = message;
                        }
                        retry_at = Instant::now() + Duration::from_secs(1);
                    }
                }
            }
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        thread::sleep(Duration::from_millis(50));
        if stop.load(Ordering::SeqCst) {
            if let Some(stream) = stream.take() {
                stream.stop();
            }
            break;
        }
        if Instant::now() >= next_poll {
            next_poll = Instant::now() + Duration::from_millis(250);
            let stale = stream.as_mut().is_some_and(|active| active.is_stale());
            if stale {
                if let Some(stream) = stream.take() {
                    stream.stop();
                }
                retry_at = Instant::now();
                if events.send(SystemEvent::Stopped).is_err() {
                    break;
                }
            }
        }
    }
}

fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    words.sort();
    words.dedup();
    words
}

fn same_speech(a: &str, b: &str) -> bool {
    let left = words(a);
    let right = words(b);
    if left.is_empty() || right.is_empty() {
        return false;
    }
    let shared = left.iter().filter(|word| right.contains(word)).count();
    let union = left.len() + right.len() - shared;
    shared as f32 / union as f32 > 0.6
}

fn enqueue(work_tx: &mpsc::SyncSender<Segment>, pending: &AtomicUsize, segment: Segment) {
    pending.fetch_add(1, Ordering::SeqCst);
    if work_tx.send(segment).is_err() {
        pending.fetch_sub(1, Ordering::SeqCst);
    }
}

fn send_line(
    line: Line,
    emitted: &mut Vec<(usize, f64, String)>,
    tx: &Sender<Line>,
    inflight: &AtomicUsize,
) {
    let echo = emitted.iter().any(|(channel, at, text)| {
        *channel != line.channel && (at - line.at).abs() < 4.0 && same_speech(text, &line.text)
    });
    if !echo {
        emitted.push((line.channel, line.at, line.text.clone()));
        if emitted.len() > 8 {
            emitted.remove(0);
        }
        inflight.fetch_add(1, Ordering::SeqCst);
        if tx.send(line).is_err() {
            inflight.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frames: usize, rate: u32) -> Vec<f32> {
        let per_frame = rate as usize * FRAME_MS as usize / 1000;
        (0..frames * per_frame)
            .map(|index| {
                let t = index as f32 / rate as f32;
                (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.4
            })
            .collect()
    }

    #[test]
    fn a_phrase_becomes_one_segment() {
        let mut gate = Gate::new(0, 48_000);
        let mut segments = gate.push(&tone(20, 48_000));
        segments.extend(gate.push(&vec![0.0; 48_000 * 20 * 30 / 1000]));
        assert_eq!(segments.len(), 1);
        assert!(segments[0].samples.len() > 48_000 / 2);
    }

    #[test]
    fn flush_emits_speech_without_trailing_silence() {
        let mut gate = Gate::new(0, 48_000);
        let mut segments = gate.push(&tone(15, 48_000));
        assert!(segments.is_empty());
        let segment = gate.flush().expect("partial speech should flush");
        assert!(segment.samples.len() > 48_000 / 3);
        assert!(gate.flush().is_none());
        segments.clear();
    }

    #[test]
    fn handle_tracks_pending_and_inflight_work() {
        let handle = Handle {
            stop: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
            level: Arc::new(AtomicU32::new(0)),
            done: Arc::new(AtomicBool::new(false)),
            pending: Arc::new(AtomicUsize::new(0)),
            inflight: Arc::new(AtomicUsize::new(0)),
            echo_ranges: Arc::new(Mutex::new(Vec::new())),
            error: Arc::new(Mutex::new(None)),
        };
        assert!(!handle.has_work());
        handle.pending.fetch_add(1, Ordering::SeqCst);
        assert!(handle.has_work());
        handle.pending.fetch_sub(1, Ordering::SeqCst);
        handle.inflight.fetch_add(1, Ordering::SeqCst);
        assert!(handle.has_work());
        handle.line_consumed();
        assert!(!handle.has_work());
        handle.cancel();
        assert!(handle.cancel.load(Ordering::SeqCst));
    }

    #[test]
    fn silence_is_not_speech() {
        let mut gate = Gate::new(0, 48_000);
        let silence = vec![0.0; 48_000 * 20 * 30 / 1000];
        assert!(gate.push(&silence).is_empty());
    }

    #[test]
    fn odd_rates_still_detect_speech() {
        let mut gate = Gate::new(0, 44_100);
        let mut segments = gate.push(&tone(20, 44_100));
        segments.extend(gate.push(&vec![0.0; 44_100 * 20 * 30 / 1000]));
        assert_eq!(segments.len(), 1);
    }

    #[test]
    fn the_same_words_match_across_channels() {
        assert!(same_speech(
            "Punto 1. El presupuesto del trimestre.",
            "punto 1 el presupuesto del trimestre"
        ));
        assert!(!same_speech(
            "Punto 1. El presupuesto del trimestre.",
            "Contratar a dos ingenieros"
        ));
    }

    #[test]
    fn capture_loop_keeps_recording_across_system_restart() {
        let path = std::env::temp_dir().join(format!("tenca-loop-{}.wav", std::process::id()));
        let recorder = Recorder::create(&path).unwrap();
        let mic_sink = Arc::new(Mutex::new(vec![0.0f32; 4800]));
        let mic_rate = Arc::new(Mutex::new(Some(48_000)));
        let (events_tx, events_rx) = mpsc::channel();
        let (work_tx, work_rx) = mpsc::sync_channel::<Segment>(16);
        let stop = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));
        let level = Arc::new(AtomicU32::new(0));
        let pending = Arc::new(AtomicUsize::new(0));
        let first = crate::system::SampleSink::new();
        first.extend(&vec![0.0f32; 4800]);
        events_tx
            .send(SystemEvent::Ready {
                sink: first,
                rate: 48_000,
            })
            .unwrap();
        let ctx = CaptureLoop {
            stop: stop.clone(),
            level,
            done: done.clone(),
            pending,
            mic_sink: mic_sink.clone(),
            mic_rate: mic_rate.clone(),
            sys_events: events_rx,
            work_tx,
            recorder: Some(recorder),
            started: Instant::now(),
            streaming: true,
            echo_ranges: Arc::new(Mutex::new(Vec::new())),
        };
        let handle = thread::spawn(move || run_capture_loop(ctx));
        thread::sleep(Duration::from_millis(70));
        events_tx.send(SystemEvent::Stopped).unwrap();
        thread::sleep(Duration::from_millis(70));
        let second = crate::system::SampleSink::new();
        second.extend(&vec![0.0f32; 441]);
        mic_sink.lock().unwrap().extend(vec![0.0f32; 480]);
        events_tx
            .send(SystemEvent::Ready {
                sink: second,
                rate: 44_100,
            })
            .unwrap();
        thread::sleep(Duration::from_millis(70));
        stop.store(true, Ordering::SeqCst);
        handle.join().unwrap();
        assert!(done.load(Ordering::SeqCst));
        drop(work_rx);
        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.spec().channels, 2);
        let frames = reader.into_samples::<i16>().count() / 2;
        assert!((frames as isize - 1760).abs() <= 4, "frames={frames}");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn gate_timestamps_follow_their_base() {
        let samples = tone(15, 48_000);
        let mut first = Gate::new_at(1, 48_000, 5.0);
        let _ = first.push(&samples);
        let first_segment = first.flush().expect("first segment");
        assert!((first_segment.at - 5.0).abs() < 0.05, "at={}", first_segment.at);
        let mut second = Gate::new_at(1, 48_000, 12.0);
        let _ = second.push(&samples);
        let second_segment = second.flush().expect("second segment");
        assert!(
            (second_segment.at - first_segment.at - 7.0).abs() < 0.01,
            "first={} second={}",
            first_segment.at,
            second_segment.at
        );
    }

    #[test]
    fn gap_silence_matches_microphone_duration() {
        assert_eq!(gap_silence_count(480, 48_000, 48_000), 480);
        assert_eq!(gap_silence_count(480, 48_000, 44_100), 441);
        assert_eq!(gap_silence_count(0, 48_000, 48_000), 0);
    }

    #[test]
    fn recorder_stays_aligned_across_gap_and_rate_change() {
        let path =
            std::env::temp_dir().join(format!("tenca-record-gap-{}.wav", std::process::id()));
        let mut recorder = Recorder::create(&path).unwrap();
        recorder.set_rates(48_000, 48_000);
        let mic = vec![0.5f32; 480];
        let sys = vec![0.25f32; 480];
        for _ in 0..10 {
            recorder.push(&mic, &sys).unwrap();
        }
        let zeros = vec![0.0f32; gap_silence_count(mic.len(), 48_000, 48_000)];
        for _ in 0..10 {
            recorder.push(&mic, &zeros).unwrap();
        }
        recorder.set_sys_rate(44_100);
        let sys_44 = vec![0.25f32; 441];
        for _ in 0..10 {
            recorder.push(&mic, &sys_44).unwrap();
        }
        recorder.finish().unwrap();

        let reader = hound::WavReader::open(&path).unwrap();
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.spec().channels, 2);
        let samples: Vec<i16> = reader.into_samples::<i16>().map(|s| s.unwrap()).collect();
        let frames = samples.len() / 2;
        assert!(
            (frames as isize - 4800).abs() <= 2,
            "unexpected frames {frames}"
        );
        assert!((samples[0] - 16383).abs() <= 1);
        assert!((samples[1] - 8191).abs() <= 1);
        assert!((samples[3200] - 16383).abs() <= 1);
        assert!((samples[3201] - 0).abs() <= 1);
        assert!((samples[6400] - 16383).abs() <= 1);
        assert!((samples[6401] - 8191).abs() <= 1);
        let _ = std::fs::remove_file(&path);
    }

    fn speech_like(seconds: f64, rate: u32, offset: f32) -> Vec<f32> {
        let count = (seconds * rate as f64) as usize;
        (0..count)
            .map(|index| {
                let t = (index as f32 / rate as f32) + offset;
                let carrier = (2.0 * std::f32::consts::PI * 173.0 * t).sin()
                    + 0.55 * (2.0 * std::f32::consts::PI * 311.0 * t + 0.7).sin()
                    + 0.3 * (2.0 * std::f32::consts::PI * 523.0 * t + 1.1).sin();
                let envelope = 0.35 + 0.65 * (2.0 * std::f32::consts::PI * 2.3 * t).sin().abs();
                (carrier * envelope * 0.22) as f32
            })
            .collect()
    }

    #[test]
    fn speaker_echo_is_recognized_in_the_microphone_channel() {
        let rate = 48_000;
        let system = speech_like(9.0, rate, 0.0);
        let mut history = EchoHistory::new();
        history.append(0.0, &system, rate);

        let at = 5.0f64;
        let delay = 0.18f64;
        let seconds = 2.5;
        let start = ((at - delay).max(0.0) * rate as f64) as usize;
        let count = (seconds * rate as f64) as usize;
        let mic: Vec<f32> = system[start..start + count]
            .iter()
            .map(|sample| sample * 0.35 + 0.002)
            .collect();
        let echo = Segment {
            channel: 0,
            at,
            samples: mic,
            rate,
        };
        assert!(looks_like_echo(&echo, &history));

        let user: Vec<f32> = {
            let mut state = 0x1234_5678u32;
            let mut smooth = 0.0f32;
            (0..segment_samples(seconds, rate))
                .map(|index| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    let noise = (state as f32 / u32::MAX as f32) - 0.5;
                    smooth = 0.9 * smooth + 0.1 * noise;
                    let envelope = 0.35
                        + 0.65
                            * (2.0 * std::f32::consts::PI * 1.7 * index as f32 / rate as f32)
                                .sin()
                                .abs();
                    smooth * envelope * 0.6
                })
                .collect()
        };
        let spoken = Segment {
            channel: 0,
            at,
            samples: user,
            rate,
        };
        assert!(!looks_like_echo(&spoken, &history));
    }

    fn segment_samples(seconds: f64, rate: u32) -> usize {
        (seconds * rate as f64) as usize
    }

    #[test]
    fn batch_lines_split_channels_filter_echo_and_map_speakers() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let path = std::env::temp_dir().join(format!("tenca-batch-{}.wav", std::process::id()));
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 2,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for _ in 0..16_000 {
            writer.write_sample(0i16).unwrap();
            writer.write_sample(0i16).unwrap();
        }
        writer.finalize().unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mic = r#"{"text":"user speaks remote echo We should ship","segments":[
            {"start":0.2,"end":1.0,"text":"user speaks"},
            {"start":2.0,"end":3.0,"text":"remote echo"},
            {"start":4.0,"end":5.0,"text":"We should ship"}
        ]}"#;
        let system = r#"{"text":"remote echo We should ship","segments":[
            {"start":1.0,"end":3.0,"text":"remote echo","speaker":2},
            {"start":4.0,"end":5.0,"text":"We should ship","speaker":0}
        ]}"#;
        let server = std::thread::spawn(move || {
            let mut bodies = Vec::new();
            for response in [mic, system] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0u8; 4096];
                loop {
                    let n = stream.read(&mut buffer).unwrap();
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..n]);
                    if let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&request[..end]).to_lowercase();
                        let length: usize = headers
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length:"))
                            .and_then(|value| value.trim().parse().ok())
                            .unwrap_or(0);
                        if request.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                bodies.push(request.clone());
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
            bodies
        });
        let base = format!("http://{addr}/v1");
        let lines = batch_lines(&path, &base, None, "meeting-1", &[(1.8, 3.1)]).unwrap();
        let bodies = server.join().unwrap();
        assert!(String::from_utf8_lossy(&bodies[0]).contains("name=\"diarize\"\r\n\r\n0"));
        assert!(String::from_utf8_lossy(&bodies[1]).contains("name=\"diarize\"\r\n\r\n1"));
        assert!(String::from_utf8_lossy(&bodies[1]).contains("name=\"session\"\r\n\r\nmeeting-1"));
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert_eq!(lines[0].channel, 0);
        assert_eq!(lines[0].text, "user speaks");
        assert_eq!(lines[1].channel, 1);
        assert_eq!(lines[1].text, "remote echo");
        assert_eq!(lines[1].speaker, Some(1));
        assert_eq!(lines[2].speaker, Some(2));
        assert_eq!(lines[2].text, "We should ship");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn recorder_writes_stereo_16k_wav() {
        let path = std::env::temp_dir().join(format!("tenca-record-{}.wav", std::process::id()));
        let mut recorder = Recorder::create(&path).unwrap();
        recorder.set_rates(48_000, 48_000);
        let mic = vec![0.5f32; 960];
        let sys = vec![0.25f32; 960];
        for _ in 0..10 {
            recorder.push(&mic, &sys).unwrap();
        }
        recorder.finish().unwrap();
        let reader = hound::WavReader::open(&path).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.channels, 2);
        assert_eq!(spec.sample_rate, 16_000);
        assert_eq!(spec.bits_per_sample, 16);
        assert_eq!(reader.duration(), 3200);
        let samples: Vec<i16> = reader.into_samples::<i16>().map(|s| s.unwrap()).collect();
        assert_eq!(samples.len(), 6400);
        for frame in samples.chunks(2) {
            assert!((frame[0] - 16383).abs() <= 1);
            assert!((frame[1] - 8191).abs() <= 1);
        }
        let _ = std::fs::remove_file(&path);
    }
}
