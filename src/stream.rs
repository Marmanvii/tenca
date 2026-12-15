//! Long-running capture. Each channel passes through a VAD gate, and every
//! finished utterance is transcribed and reported on the returned channel.

use crate::config::RemoteConfig;
use crate::{audio, bridge, remote, system};
use cpal::traits::StreamTrait;
use anyhow::{Context, Result};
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

pub struct Line {
    pub channel: usize,
    pub at: f64,
    pub text: String,
}

pub struct Segment {
    channel: usize,
    start: f64,
    at: f64,
    samples: Vec<f32>,
    rate: u32,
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
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .with_context(|| format!("could not create {}", path.display()))?;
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

    fn push(&mut self, mic: &[f32], sys: &[f32]) -> Result<()> {
        let (Some(mic_rs), Some(sys_rs)) = (self.mic.as_mut(), self.sys.as_mut()) else {
            return Ok(());
        };
        self.mic_pending.extend(mic_rs.push(mic));
        self.sys_pending.extend(sys_rs.push(sys));
        let frames = self.mic_pending.len().min(self.sys_pending.len());
        for index in 0..frames {
            let mixed = (self.mic_pending[index] + self.sys_pending[index]) * 0.5;
            self.writer
                .write_sample((mixed.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        self.mic_pending.drain(..frames);
        self.sys_pending.drain(..frames);
        Ok(())
    }

    fn finish(self) -> Result<()> {
        self.writer.finalize()?;
        Ok(())
    }
}

fn stamp(started: &Instant, segment: &mut Segment) {
    let now = started.elapsed().as_secs_f64();
    let span = segment.samples.len() as f64 / segment.rate as f64;
    segment.at = (now - span).max(0.0);
}

#[derive(Clone)]
pub struct Handle {
    stop: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    level: Arc<AtomicU32>,
    done: Arc<AtomicBool>,
    pending: Arc<AtomicUsize>,
    inflight: Arc<AtomicUsize>,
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
}

struct Gate {
    vad: webrtc_vad::Vad,
    channel: usize,
    rate: u32,
    input_rate: u32,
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
    fn new(channel: usize, rate: u32) -> Self {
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
            start: self.start_sample as f64 / self.rate as f64,
            at: 0.0,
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
            start: self.start_sample as f64 / self.rate as f64,
            at: 0.0,
            samples,
            rate: self.rate,
        })
    }
}

pub fn start(base: String) -> Result<(Handle, Receiver<Line>)> {
    start_with_audio(base, None, None)
}

pub fn start_with_audio(
    base: String,
    remote_config: Option<RemoteConfig>,
    audio_path: Option<PathBuf>,
) -> Result<(Handle, Receiver<Line>)> {
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = Arc::new(AtomicBool::new(false));
    let level = Arc::new(AtomicU32::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let pending = Arc::new(AtomicUsize::new(0));
    let inflight = Arc::new(AtomicUsize::new(0));
    let mic_sink: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let sys_sink = system::SampleSink::new();
    let mic_rate = Arc::new(Mutex::new(None::<u32>));
    let sys_rate = Arc::new(Mutex::new(None::<u32>));
    let recorder = match audio_path {
        Some(path) => Some(Recorder::create(&path)?),
        None => None,
    };

    {
        let sink = mic_sink.clone();
        let stop = stop.clone();
        let rate = mic_rate.clone();
        thread::spawn(move || match audio::open_mic(sink) {
            Ok((stream, captured_rate)) => {
                *rate.lock().unwrap() = Some(captured_rate);
                if stream.play().is_err() {
                    return;
                }
                while !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(100));
                }
                drop(stream);
            }
            Err(err) => eprintln!("mic: {err:#}"),
        });
    }

    {
        let sink = sys_sink.clone();
        let stop = stop.clone();
        let rate = sys_rate.clone();
        thread::spawn(move || match system::start(sink) {
            Ok(stream) => {
                *rate.lock().unwrap() = Some(stream.rate);
                while !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(100));
                }
                stream.stop();
            }
            Err(err) => eprintln!("system audio: {err:#}"),
        });
    }

    let (work_tx, work_rx) = mpsc::sync_channel::<Segment>(16);
    let (line_tx, line_rx) = mpsc::channel::<Line>();

    let started = Instant::now();
    {
        let stop = stop.clone();
        let level = level.clone();
        let done = done.clone();
        let pending = pending.clone();
        thread::spawn(move || {
            let mut gates: Option<(Gate, Gate)> = None;
            let mut recorder = recorder;
            loop {
                let stopping = stop.load(Ordering::SeqCst);
                if gates.is_none() {
                    let mic = *mic_rate.lock().unwrap();
                    let sys = *sys_rate.lock().unwrap();
                    if let (Some(mic), Some(sys)) = (mic, sys) {
                        gates = Some((Gate::new(0, mic), Gate::new(1, sys)));
                        if let Some(recorder) = recorder.as_mut() {
                            recorder.set_rates(mic, sys);
                        }
                    }
                }
                if let Some((mine, theirs)) = gates.as_mut() {
                    let mic_chunk = std::mem::take(&mut *mic_sink.lock().unwrap());
                    let peak = mic_chunk
                        .iter()
                        .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
                    level.store(peak.to_bits(), Ordering::Relaxed);
                    let mut mic_segments = mine.push(&mic_chunk);
                    let sys_chunk = sys_sink.take();
                    let mut sys_segments = theirs.push(&sys_chunk);
                    if stopping {
                        if let Some(segment) = mine.flush() {
                            mic_segments.push(segment);
                        }
                        if let Some(segment) = theirs.flush() {
                            sys_segments.push(segment);
                        }
                    }
                    for mut segment in mic_segments {
                        stamp(&started, &mut segment);
                        enqueue(&work_tx, &pending, segment);
                    }
                    for mut segment in sys_segments {
                        stamp(&started, &mut segment);
                        enqueue(&work_tx, &pending, segment);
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
            done.store(true, Ordering::SeqCst);
        });
    }

    {
        let cancel = cancel.clone();
        let pending = pending.clone();
        let inflight = inflight.clone();
        thread::spawn(move || {
            let transcribe = |wav: &[u8]| -> Result<String> {
                match &remote_config {
                    Some(settings) => remote::transcribe(wav, &base, settings),
                    None => bridge::transcribe(wav, &base),
                }
            };
            let mut held: Option<(Line, Instant)> = None;
            let mut emitted: Vec<(usize, f64, String)> = Vec::new();
            loop {
                if cancel.load(Ordering::SeqCst) {
                    if let Some((line, _)) = held.take() {
                        emit(line, &mut emitted, &line_tx, &pending, &inflight);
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
                        let result = transcribe(&wav);
                        if cancel.load(Ordering::SeqCst) {
                            pending.fetch_sub(1, Ordering::SeqCst);
                            if let Some((line, _)) = held.take() {
                                emit(line, &mut emitted, &line_tx, &pending, &inflight);
                            }
                            break;
                        }
                        match result {
                            Ok(text) if !text.trim().is_empty() => {
                                let line = Line {
                                    channel: segment.channel,
                                    at: segment.at,
                                    text: text.trim().to_string(),
                                };
                                if line.channel == 1 {
                                    emit(line, &mut emitted, &line_tx, &pending, &inflight);
                                } else {
                                    if let Some((old, _)) = held.take() {
                                        emit(old, &mut emitted, &line_tx, &pending, &inflight);
                                    }
                                    held = Some((line, Instant::now()));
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
                            emit(line, &mut emitted, &line_tx, &pending, &inflight);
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
                    emit(line, &mut emitted, &line_tx, &pending, &inflight);
                }
            }
        });
    }

    Ok((
        Handle {
            stop,
            cancel,
            level,
            done,
            pending,
            inflight,
        },
        line_rx,
    ))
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

fn emit(
    line: Line,
    emitted: &mut Vec<(usize, f64, String)>,
    tx: &Sender<Line>,
    pending: &AtomicUsize,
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
    pending.fetch_sub(1, Ordering::SeqCst);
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
    fn recorder_mixes_and_writes_a_16k_wav() {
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
        assert_eq!(spec.channels, 1);
        assert_eq!(spec.sample_rate, 16_000);
        assert_eq!(spec.bits_per_sample, 16);
        assert_eq!(reader.duration(), 3200);
        let samples: Vec<i16> = reader.into_samples::<i16>().map(|s| s.unwrap()).collect();
        assert_eq!(samples.len(), 3200);
        assert!(samples.iter().all(|sample| (*sample - 12287).abs() <= 1));
        let _ = std::fs::remove_file(&path);
    }
}
