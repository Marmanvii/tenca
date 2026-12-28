//! Capture, stereo recording and resampling helpers.

use crate::errors;
use crate::tr;
use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Recording {
    pub samples: Vec<f32>,
    pub rate: u32,
}

pub struct Mic {
    stream: cpal::Stream,
    hold: Option<cpal::Stream>,
}

impl Mic {
    pub fn play(&self) -> Result<(), cpal::Error> {
        self.stream.play()?;
        if let Some(hold) = &self.hold {
            let _ = hold.play();
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn activate_default_input() {
    use coreaudio::{AudioObject, Scope, System, SYSTEM_DEFAULT_INPUT};

    let system = AudioObject::<System>::default();
    if let Ok(device) = system.current_device(Scope::Input) {
        let _ = system.set_property(SYSTEM_DEFAULT_INPUT, device.id());
    }
}

#[cfg(not(target_os = "macos"))]
fn activate_default_input() {}

#[cfg(target_os = "macos")]
fn output_hold(host: &cpal::Host, input: &cpal::Device) -> Option<cpal::Stream> {
    let name = input.description().ok()?.name().to_string();
    let output = host.output_devices().ok()?.find(|candidate| {
        candidate
            .description()
            .ok()
            .is_some_and(|description| description.name() == name)
    })?;
    let supported = output.default_output_config().ok()?;
    let config: cpal::StreamConfig = supported.into();
    let on_error = |err| eprintln!("audio hold: {err}");
    match supported.sample_format() {
        cpal::SampleFormat::F32 => output
            .build_output_stream(
                config,
                |data: &mut [f32], _: &_| data.fill(0.0),
                on_error,
                None,
            )
            .ok(),
        cpal::SampleFormat::I16 => output
            .build_output_stream(
                config,
                |data: &mut [i16], _: &_| data.fill(0),
                on_error,
                None,
            )
            .ok(),
        cpal::SampleFormat::I32 => output
            .build_output_stream(
                config,
                |data: &mut [i32], _: &_| data.fill(0),
                on_error,
                None,
            )
            .ok(),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
fn output_hold(_host: &cpal::Host, _input: &cpal::Device) -> Option<cpal::Stream> {
    None
}

/// Keeps the input open and appends mono samples to `sink`.
pub fn open_mic(sink: Arc<Mutex<Vec<f32>>>) -> Result<(Mic, u32)> {
    let host = cpal::default_host();
    activate_default_input();
    let device = host.default_input_device().ok_or_else(|| {
        anyhow!(
            "{}",
            tr!("No microphone was found. Check that one is connected and enabled.")
        )
    })?;
    let supported = device.default_input_config().map_err(|_| {
        anyhow!(
            "{}",
            tr!("The microphone didn't offer a recording format Tenca can use.")
        )
    })?;
    let rate = supported.sample_rate();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;

    let on_error = |err| eprintln!("audio: {err}");

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => {
            let sink = sink.clone();
            device
                .build_input_stream(
                    config,
                    move |data: &[f32], _: &_| {
                        let mono = to_mono(data, channels);
                        sink.lock().unwrap().extend_from_slice(&mono);
                    },
                    on_error,
                    None,
                )
                .map_err(|_| anyhow!("{}", tr!("The microphone couldn't be opened.")))?
        }
        cpal::SampleFormat::I16 => {
            let sink = sink.clone();
            device
                .build_input_stream(
                    config,
                    move |data: &[i16], _: &_| {
                        let floats: Vec<f32> = data.iter().map(|s| *s as f32 / 32768.0).collect();
                        let mono = to_mono(&floats, channels);
                        sink.lock().unwrap().extend_from_slice(&mono);
                    },
                    on_error,
                    None,
                )
                .map_err(|_| anyhow!("{}", tr!("The microphone couldn't be opened.")))?
        }
        other => {
            return Err(anyhow!(
                "{}",
                tr!(
                    "The microphone uses an unsupported sample format ({format}).",
                    format = format!("{other:?}")
                )
            ));
        }
    };
    let hold = output_hold(&host, &device);

    Ok((Mic { stream, hold }, rate))
}

pub fn record(seconds: f32) -> Result<Recording> {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let (mic, rate) = open_mic(sink.clone())?;
    mic.play()?;
    std::thread::sleep(Duration::from_secs_f32(seconds));
    drop(mic);
    let samples = std::mem::take(&mut *sink.lock().unwrap());
    Ok(Recording { samples, rate })
}

fn to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Windowed sinc resampling. A plain linear pass folds everything above the
/// output Nyquist back into the speech band, which is where sibilants live.
pub fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    const TAPS: usize = 31;
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let cutoff = 0.45 * to as f32 / from as f32;
    let ratio = from as f64 / to as f64;
    let out_len = (samples.len() as f64 / ratio).floor() as usize;
    let half = (TAPS as isize - 1) / 2;

    (0..out_len)
        .map(|index| {
            let center = index as f64 * ratio;
            let base = center.floor() as isize;
            let frac = (center - base as f64) as f32;
            let mut value = 0.0;
            let mut weight_sum = 0.0;
            for tap in 0..TAPS {
                let distance = (tap as isize - half) as f32 - frac;
                let sinc = if distance.abs() < 1e-6 {
                    2.0 * cutoff
                } else {
                    (2.0 * std::f32::consts::PI * cutoff * distance).sin()
                        / (std::f32::consts::PI * distance)
                };
                let window = 0.54
                    - 0.46 * (2.0 * std::f32::consts::PI * tap as f32 / (TAPS as f32 - 1.0)).cos();
                let weight = sinc * window;
                let position = base + tap as isize - half;
                let sample = samples
                    .get(position.clamp(0, samples.len() as isize - 1) as usize)
                    .copied()
                    .unwrap_or(0.0);
                value += sample * weight;
                weight_sum += weight;
            }
            if weight_sum.abs() > 1e-9 {
                value / weight_sum
            } else {
                value
            }
        })
        .collect()
}

pub(crate) fn resample_linear(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = from as f64 / to as f64;
    let out_len = (samples.len() as f64 / ratio).floor() as usize;
    (0..out_len)
        .map(|i| {
            let pos = i as f64 * ratio;
            let idx = pos.floor() as usize;
            let frac = (pos - idx as f64) as f32;
            let a = samples[idx.min(samples.len() - 1)];
            let b = samples[(idx + 1).min(samples.len() - 1)];
            a + (b - a) * frac
        })
        .collect()
}

/// Streaming linear resampler with fractional carry between chunks.
pub struct StreamResampler {
    from: u32,
    to: u32,
    ratio: f64,
    next: f64,
    previous: f32,
}

impl StreamResampler {
    pub fn new(from: u32, to: u32) -> Self {
        let ratio = if to == 0 {
            1.0
        } else {
            from as f64 / to as f64
        };
        Self {
            from,
            to,
            ratio,
            next: 0.0,
            previous: 0.0,
        }
    }

    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        if self.from == self.to || samples.is_empty() {
            return samples.to_vec();
        }
        let mut out = Vec::with_capacity((samples.len() as f64 / self.ratio).ceil() as usize + 1);
        let len = samples.len() as f64;
        let mut pos = self.next;
        loop {
            if pos > len - 1.0 {
                break;
            }
            let index = pos.floor() as isize;
            let frac = pos - index as f64;
            let a = if index < 0 {
                self.previous
            } else {
                samples[index as usize]
            };
            if index + 1 >= samples.len() as isize && frac > 0.0 {
                break;
            }
            let b = if index + 1 < 0 {
                self.previous
            } else {
                samples.get((index + 1) as usize).copied().unwrap_or(a)
            };
            out.push(a + (b - a) * frac as f32);
            pos += self.ratio;
        }
        if let Some(last) = samples.last() {
            self.previous = *last;
        }
        self.next = pos - len;
        out
    }
}

/// 16 kHz mono WAV, ready for `/v1/audio/transcriptions`.
pub fn wav_16k(recording: &Recording) -> Result<Vec<u8>> {
    let samples = resample(&recording.samples, recording.rate, 16_000);
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut out, spec)?;
        for sample in samples {
            writer.write_sample((sample.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        writer.finalize()?;
    }
    Ok(out.into_inner())
}

/// Reads a saved 16 kHz WAV into microphone (left) and system (right) channels.
pub fn read_stereo(path: &Path) -> Result<(Recording, Recording)> {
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
            tr!("The recording isn't a 16-bit WAV file Tenca can use.")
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
    let mut mic = Vec::new();
    let mut sys = Vec::new();
    if channels == 1 {
        mic.extend(raw.into_iter().map(|sample| sample as f32 / 32768.0));
    } else {
        for frame in raw.chunks(channels) {
            if frame.len() < 2 {
                continue;
            }
            mic.push(frame[0] as f32 / 32768.0);
            sys.push(frame[1] as f32 / 32768.0);
        }
    }
    Ok((
        Recording {
            samples: mic,
            rate: spec.sample_rate,
        },
        Recording {
            samples: sys,
            rate: spec.sample_rate,
        },
    ))
}

/// Two channels at 16 kHz, left padded or trimmed to match.
pub fn stereo_wav(left: &Recording, right: &Recording) -> Result<Vec<u8>> {
    let a = resample(&left.samples, left.rate, 16_000);
    let b = resample(&right.samples, right.rate, 16_000);
    let frames = a.len().max(b.len());
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut out, spec)?;
        for frame in 0..frames {
            for side in [&a, &b] {
                let sample = side.get(frame).copied().unwrap_or(0.0);
                writer.write_sample((sample.clamp(-1.0, 1.0) * 32767.0) as i16)?;
            }
        }
        writer.finalize()?;
    }
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, rate: u32, samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|index| (2.0 * std::f32::consts::PI * freq * index as f32 / rate as f32).sin())
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn keeps_the_speech_band() {
        let input = sine(1_000.0, 48_000, 16_000);
        let output = resample(&input, 48_000, 16_000);
        assert!((rms(&output) - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.1);
    }

    #[test]
    fn silence_stays_silent() {
        let input = vec![0.0f32; 16_000];
        let output = resample(&input, 48_000, 16_000);
        assert!(rms(&output) < 1e-6);
    }

    #[test]
    fn streaming_resampler_keeps_rate_across_chunks() {
        let input = sine(1_000.0, 48_000, 48_000);
        let mut resampler = StreamResampler::new(48_000, 16_000);
        let mut output = Vec::new();
        for chunk in input.chunks(960) {
            output.extend(resampler.push(chunk));
        }
        assert_eq!(output.len(), 16_000);
        assert!((output.len() as f64 / 16_000.0 - 1.0).abs() < 0.001);
    }

    #[test]
    fn streaming_resampler_matches_length_for_odd_rates() {
        let input = sine(440.0, 44_100, 44_100);
        let mut resampler = StreamResampler::new(44_100, 16_000);
        let mut output = Vec::new();
        for chunk in input.chunks(883) {
            output.extend(resampler.push(chunk));
        }
        assert!(
            (output.len() as i64 - 16_000).abs() <= 2,
            "{}",
            output.len()
        );
    }

    #[test]
    fn rejects_what_would_alias() {
        let input = sine(10_000.0, 48_000, 16_000);
        let output = resample(&input, 48_000, 16_000);
        assert!(
            rms(&output) < 0.05,
            "aliased energy leaked through: {}",
            rms(&output)
        );
    }
}
