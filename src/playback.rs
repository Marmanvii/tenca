//! Plays saved meeting audio through the default output device.

use crate::errors;
use crate::tr;
use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const NO_SEEK: u32 = u32::MAX;

pub struct Playback {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    seek: Arc<AtomicU32>,
    duration: f64,
    path: PathBuf,
    thread: Option<JoinHandle<()>>,
}

impl Playback {
    pub fn start(path: &Path) -> Result<Self> {
        Self::start_at(path, 0.0)
    }

    pub fn start_at(path: &Path, fraction: f32) -> Result<Self> {
        let clip = read_clip(path)?;
        let samples = Arc::new(clip.samples);
        let file_rate = clip.rate;
        let duration = clip.duration;
        let initial = fraction.clamp(0.0, 1.0);
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(initial.to_bits()));
        let seek = Arc::new(AtomicU32::new(NO_SEEK));

        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let thread = {
            let stop = stop.clone();
            let paused = paused.clone();
            let finished = finished.clone();
            let progress = progress.clone();
            let seek = seek.clone();
            thread::spawn(move || {
                let error_tx = ready_tx.clone();
                if let Err(err) = run_output(
                    samples,
                    file_rate,
                    stop,
                    paused,
                    finished,
                    progress,
                    seek,
                    initial,
                    ready_tx,
                ) {
                    eprintln!("playback: {err:#}");
                    let _ = error_tx.send(Err(format!("{err:#}")));
                }
            })
        };

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Self {
                stop,
                paused,
                finished,
                progress,
                seek,
                duration,
                path: path.to_path_buf(),
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                stop.store(true, Ordering::SeqCst);
                let _ = thread.join();
                Err(anyhow!(err))
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                let _ = thread.join();
                Err(anyhow!(
                    "{}",
                    tr!("The audio output device didn't respond. Check your sound output and try again.")
                ))
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn duration(&self) -> f64 {
        self.duration
    }

    pub fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    /// Returns whether playback is now paused.
    pub fn toggle_pause(&self) -> bool {
        let paused = !self.paused.load(Ordering::SeqCst);
        self.paused.store(paused, Ordering::SeqCst);
        paused
    }

    pub fn seek(&self, fraction: f32) {
        let fraction = fraction.clamp(0.0, 1.0);
        self.progress.store(fraction.to_bits(), Ordering::Relaxed);
        self.seek.store(fraction.to_bits(), Ordering::Release);
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Clip {
    samples: Vec<i16>,
    rate: u32,
    duration: f64,
}

fn read_clip(path: &Path) -> Result<Clip> {
    let mut reader = hound::WavReader::open(path).map_err(|err| match err {
        hound::Error::IoError(io) => anyhow!(
            "{}",
            tr!(
                "Couldn't open the recording: {reason}.",
                reason = errors::io_problem(&io)
            )
        ),
        other => anyhow!(
            "{}",
            tr!(
                "Couldn't read the recording: {error}.",
                error = other.to_string()
            )
        ),
    })?;
    let spec = reader.spec();
    if spec.sample_format != hound::SampleFormat::Int || spec.bits_per_sample != 16 {
        return Err(anyhow!(
            "{}",
            tr!("The recording isn't a 16-bit WAV file Tenca can play.")
        ));
    }
    let channels = spec.channels.max(1) as usize;
    let raw: Vec<i16> = reader
        .samples::<i16>()
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|err| match err {
            hound::Error::IoError(io) => anyhow!(
                "{}",
                tr!(
                    "Couldn't read the recording: {error}.",
                    error = errors::io_problem(&io)
                )
            ),
            other => anyhow!(
                "{}",
                tr!(
                    "The recording is damaged or incomplete: {error}.",
                    error = other.to_string()
                )
            ),
        })?;
    let samples = if channels == 1 {
        raw
    } else {
        raw.chunks(channels)
            .map(|frame| {
                let sum: i32 = frame.iter().map(|sample| *sample as i32).sum();
                (sum / channels as i32) as i16
            })
            .collect()
    };
    let rate = spec.sample_rate;
    if rate == 0 || samples.is_empty() {
        return Err(anyhow!("{}", tr!("The recording is empty.")));
    }
    let duration = samples.len() as f64 / rate as f64;
    Ok(Clip {
        samples,
        rate,
        duration,
    })
}

pub fn duration(path: &Path) -> f64 {
    let Ok(reader) = hound::WavReader::open(path) else {
        return 0.0;
    };
    let spec = reader.spec();
    if spec.sample_rate == 0 {
        return 0.0;
    }
    reader.duration() as f64 / spec.sample_rate as f64
}

#[allow(clippy::too_many_arguments)]
fn run_output(
    samples: Arc<Vec<i16>>,
    file_rate: u32,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    seek: Arc<AtomicU32>,
    initial: f32,
    ready_tx: std::sync::mpsc::Sender<Result<(), String>>,
) -> Result<()> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| anyhow!("{}", tr!("No audio output device is available.")))?;
    let supported = device
        .default_output_config()
        .map_err(|_| {
            anyhow!(
                "{}",
                tr!("The audio output device didn't offer a playback format Tenca can use.")
            )
        })?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let stream = match format {
        cpal::SampleFormat::F32 => build_stream::<f32>(
            &device,
            &config,
            samples.clone(),
            file_rate,
            stop.clone(),
            paused.clone(),
            finished.clone(),
            progress.clone(),
            seek.clone(),
            initial,
        )?,
        cpal::SampleFormat::I16 => build_stream::<i16>(
            &device,
            &config,
            samples.clone(),
            file_rate,
            stop.clone(),
            paused.clone(),
            finished.clone(),
            progress.clone(),
            seek.clone(),
            initial,
        )?,
        cpal::SampleFormat::U16 => build_stream::<u16>(
            &device,
            &config,
            samples.clone(),
            file_rate,
            stop.clone(),
            paused.clone(),
            finished.clone(),
            progress.clone(),
            seek.clone(),
            initial,
        )?,
        cpal::SampleFormat::I32 => build_stream::<i32>(
            &device,
            &config,
            samples.clone(),
            file_rate,
            stop.clone(),
            paused.clone(),
            finished.clone(),
            progress.clone(),
            seek.clone(),
            initial,
        )?,
        cpal::SampleFormat::U32 => build_stream::<u32>(
            &device,
            &config,
            samples.clone(),
            file_rate,
            stop.clone(),
            paused.clone(),
            finished.clone(),
            progress.clone(),
            seek.clone(),
            initial,
        )?,
        cpal::SampleFormat::F64 => build_stream::<f64>(
            &device,
            &config,
            samples.clone(),
            file_rate,
            stop.clone(),
            paused.clone(),
            finished.clone(),
            progress.clone(),
            seek.clone(),
            initial,
        )?,
        other => {
            return Err(anyhow!(
                "{}",
                tr!(
                    "The audio output device uses an unsupported sample format ({format}).",
                    format = format!("{other:?}")
                )
            ));
        }
    };
    stream
        .play()
        .map_err(|_| {
            anyhow!(
                "{}",
                tr!("The audio output device couldn't start playback.")
            )
        })?;
    let _ = ready_tx.send(Ok(()));
    while !stop.load(Ordering::SeqCst) && !finished.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(30));
    }
    drop(stream);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    samples: Arc<Vec<i16>>,
    file_rate: u32,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    seek: Arc<AtomicU32>,
    initial: f32,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels.max(1) as usize;
    let out_rate = config.sample_rate;
    let step = file_rate as f64 / out_rate as f64;
    let mut position = initial.clamp(0.0, 1.0) as f64 * samples.len() as f64;
    let err_fn = |err: cpal::Error| eprintln!("playback: {err}");
    let stream = device
        .build_output_stream(
            config.clone(),
            move |data: &mut [T], _: &_| {
                if let Some(fraction) = take_seek(&seek) {
                    position = fraction as f64 * samples.len() as f64;
                    finished.store(false, Ordering::SeqCst);
                    progress.store(fraction.to_bits(), Ordering::Relaxed);
                }
                if stop.load(Ordering::SeqCst) || paused.load(Ordering::SeqCst) {
                    for frame in data.chunks_mut(channels) {
                        for sample in frame {
                            *sample = T::from_sample(0.0f32);
                        }
                    }
                    return;
                }
                for frame in data.chunks_mut(channels) {
                    let value = next_sample(&samples, &mut position, step, &finished, &progress);
                    let sample = T::from_sample(value);
                    for slot in frame {
                        *slot = sample;
                    }
                }
            },
            err_fn,
            None,
        )
        .map_err(|_| anyhow!("{}", tr!("Tenca couldn't open the audio output device.")))?;
    Ok(stream)
}

fn take_seek(seek: &AtomicU32) -> Option<f32> {
    let bits = seek.swap(NO_SEEK, Ordering::AcqRel);
    if bits == NO_SEEK {
        None
    } else {
        Some(f32::from_bits(bits).clamp(0.0, 1.0))
    }
}

fn next_sample(
    samples: &[i16],
    position: &mut f64,
    step: f64,
    finished: &AtomicBool,
    progress: &AtomicU32,
) -> f32 {
    if *position >= samples.len() as f64 {
        finished.store(true, Ordering::SeqCst);
        progress.store(1.0f32.to_bits(), Ordering::Relaxed);
        return 0.0;
    }
    let index = position.floor() as usize;
    let frac = (*position - index as f64) as f32;
    let a = samples[index] as f32 / 32768.0;
    let b = samples
        .get(index + 1)
        .copied()
        .unwrap_or(samples[index]) as f32
        / 32768.0;
    *position += step;
    let fraction = (*position / samples.len() as f64).clamp(0.0, 1.0) as f32;
    progress.store(fraction.to_bits(), Ordering::Relaxed);
    a + (b - a) * frac
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_tone(path: &Path, seconds: f32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        let frames = (seconds * 16_000.0) as usize;
        for index in 0..frames {
            let value = (index as f32 * 440.0 * 2.0 * std::f32::consts::PI / 16_000.0).sin();
            writer.write_sample((value * 8000.0) as i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn duration_reads_the_wav_header() {
        let path = std::env::temp_dir().join(format!("tenca-duration-{}.wav", std::process::id()));
        write_tone(&path, 1.5);
        assert!((duration(&path) - 1.5).abs() < 0.01);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn seek_request_is_consumed_once() {
        let seek = AtomicU32::new(NO_SEEK);
        assert_eq!(take_seek(&seek), None);
        seek.store(0.25f32.to_bits(), Ordering::Release);
        assert_eq!(take_seek(&seek), Some(0.25));
        assert_eq!(take_seek(&seek), None);
        seek.store(2.0f32.to_bits(), Ordering::Release);
        assert_eq!(take_seek(&seek), Some(1.0));
    }

    #[test]
    fn playable_file_must_exist() {
        let path = std::env::temp_dir().join("tenca-missing-audio.wav");
        let _ = std::fs::remove_file(&path);
        assert!(Playback::start(&path).is_err());
    }

    #[test]
    #[ignore = "plays a tone through the output device"]
    fn seek_jumps_to_another_position() {
        let path = std::env::temp_dir().join(format!("tenca-seek-{}.wav", std::process::id()));
        write_tone(&path, 2.0);
        let player = Playback::start_at(&path, 0.8).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !player.finished() && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(player.finished());
        drop(player);

        let player = Playback::start(&path).unwrap();
        player.toggle_pause();
        player.seek(0.75);
        thread::sleep(Duration::from_millis(120));
        player.toggle_pause();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !player.finished() && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(player.finished());
        drop(player);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    #[ignore = "plays a tone through the output device"]
    fn plays_a_generated_tone() {
        let path = std::env::temp_dir().join(format!("tenca-play-{}.wav", std::process::id()));
        write_tone(&path, 0.3);
        let player = Playback::start(&path).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !player.finished() && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(player.finished());
        assert!(player.progress() > 0.95);
        drop(player);
        let _ = std::fs::remove_file(&path);
    }
}
