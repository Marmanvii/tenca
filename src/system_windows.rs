//! Windows system audio through WASAPI loopback of the default render device.
//! Loopback needs no permission prompt; the stream simply mirrors what the
//! output device is playing.

use super::{Capture, Permission, SampleSink};
use anyhow::{anyhow, Context, Result};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use wasapi::{initialize_mta, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat};

pub struct Stream {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    pub rate: u32,
    stale: Arc<AtomicBool>,
}

impl Stream {
    pub fn stop(mut self) {
        self.teardown();
    }

    /// True when the capture thread exited or noticed a different default
    /// render device or mix format rate.
    pub fn is_stale(&mut self) -> bool {
        self.stale.load(Ordering::SeqCst)
            || self
                .handle
                .as_ref()
                .is_some_and(|handle| handle.is_finished())
    }

    fn teardown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.teardown();
    }
}

struct Shape {
    channels: usize,
    bytes: usize,
    float: bool,
}

fn shape_of(format: &WaveFormat) -> Result<Shape> {
    let sample_type = format.get_subformat()?;
    let bits = format.get_bitspersample() as usize;
    match (sample_type, bits) {
        (SampleType::Float, 32) => Ok(Shape {
            channels: format.get_nchannels() as usize,
            bytes: 4,
            float: true,
        }),
        (SampleType::Int, 16) => Ok(Shape {
            channels: format.get_nchannels() as usize,
            bytes: 2,
            float: false,
        }),
        (other, bits) => Err(anyhow!(
            "unsupported output format: {other} at {bits} bits per sample"
        )),
    }
}

fn samples_from(queue: &mut VecDeque<u8>, shape: &Shape, out: &mut Vec<f32>) {
    let frame_bytes = shape.channels * shape.bytes;
    while queue.len() >= frame_bytes {
        let mut sum = 0.0f32;
        for _ in 0..shape.channels {
            let value = if shape.float {
                let mut raw = [0u8; 4];
                for slot in &mut raw {
                    *slot = queue.pop_front().unwrap_or(0);
                }
                f32::from_le_bytes(raw)
            } else {
                let mut raw = [0u8; 2];
                for slot in &mut raw {
                    *slot = queue.pop_front().unwrap_or(0);
                }
                i16::from_le_bytes(raw) as f32 / 32768.0
            };
            sum += value;
        }
        out.push(sum / shape.channels as f32);
    }
}

fn output_signature(enumerator: &DeviceEnumerator) -> Result<(String, u32)> {
    let device = enumerator
        .get_default_device(Direction::Render)
        .context("no default output device")?;
    let id = device
        .get_id()
        .or_else(|_| device.get_friendlyname())
        .context("output device identifier unavailable")?;
    let client = device
        .get_iaudioclient()
        .context("output device unavailable")?;
    let format = client
        .get_mixformat()
        .context("output format unavailable")?;
    Ok((id, format.get_samplespersec()))
}

fn open(
    sink: &SampleSink,
    stop: &Arc<AtomicBool>,
    stale: &Arc<AtomicBool>,
    ready: &mpsc::Sender<Result<u32>>,
) -> Result<()> {
    initialize_mta().ok().context("COM initialisation failed")?;
    let enumerator = DeviceEnumerator::new().context("audio endpoint enumeration failed")?;
    let device = enumerator
        .get_default_device(Direction::Render)
        .context("no default output device")?;
    let device_id = device
        .get_id()
        .or_else(|_| device.get_friendlyname())
        .context("output device identifier unavailable")?;
    let mut client = device
        .get_iaudioclient()
        .context("output device unavailable")?;
    let format = client
        .get_mixformat()
        .context("output format unavailable")?;
    let rate = format.get_samplespersec();
    let shape = shape_of(&format)?;
    let (default_period, _min_period) = client.get_device_period().context("device period")?;
    let mode = StreamMode::EventsShared {
        autoconvert: false,
        buffer_duration_hns: default_period,
    };
    client
        .initialize_client(&format, Direction::Capture, mode, None)
        .context("loopback capture rejected the output format")?;
    let event = client.set_get_eventhandle().context("event handle")?;
    let capture = client.get_audiocaptureclient().context("capture client")?;
    client
        .start_stream()
        .context("could not start loopback capture")?;
    let _ = ready.send(Ok(rate));

    let mut queue: VecDeque<u8> = VecDeque::with_capacity(1 << 15);
    let mut pending: Vec<f32> = Vec::with_capacity(4096);
    let mut last_check = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        let _ = event.wait_for_event(200);
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if last_check.elapsed() >= Duration::from_millis(300) {
            last_check = Instant::now();
            let same_output = matches!(
                output_signature(&enumerator),
                Ok((id, current_rate)) if id == device_id && current_rate == rate
            );
            if !same_output {
                stale.store(true, Ordering::SeqCst);
                break;
            }
        }
        if let Err(err) = capture.read_from_device_to_deque(&mut queue) {
            eprintln!("system audio: {err}");
            continue;
        }
        pending.clear();
        samples_from(&mut queue, &shape, &mut pending);
        if !pending.is_empty() {
            sink.extend(&pending);
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

fn capture_loop(
    sink: SampleSink,
    stop: Arc<AtomicBool>,
    stale: Arc<AtomicBool>,
    ready: mpsc::Sender<Result<u32>>,
) {
    if let Err(err) = open(&sink, &stop, &stale, &ready) {
        eprintln!("system audio: {err:#}");
        let _ = ready.send(Err(err));
    }
}

pub fn start(sink: SampleSink) -> Result<Stream> {
    let stop = Arc::new(AtomicBool::new(false));
    let stale = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = mpsc::channel();
    let thread_stop = stop.clone();
    let thread_stale = stale.clone();
    let handle = thread::Builder::new()
        .name("system-audio".to_string())
        .spawn(move || capture_loop(sink, thread_stop, thread_stale, ready_tx))
        .context("could not start the capture thread")?;
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(rate)) => Ok(Stream {
            stop,
            handle: Some(handle),
            rate,
            stale,
        }),
        Ok(Err(err)) => {
            stop.store(true, Ordering::SeqCst);
            let _ = handle.join();
            Err(err)
        }
        Err(_) => {
            stop.store(true, Ordering::SeqCst);
            let _ = handle.join();
            Err(anyhow!("timed out opening the output device"))
        }
    }
}

/// Windows grants loopback capture without a per-app prompt.
pub fn permission() -> Permission {
    Permission::Authorized
}

pub fn microphone_permission() -> Permission {
    Permission::Authorized
}

/// Opens and closes a capture stream. Unlike macOS there is no permission that
/// can be denied here, so success means the output device accepted the stream.
pub fn probe() -> Result<()> {
    let sink = SampleSink::new();
    let stream = start(sink)?;
    stream.stop();
    Ok(())
}

pub fn record(seconds: f32) -> Result<Capture> {
    let sink = SampleSink::new();
    let stream = start(sink.clone())?;
    let rate = stream.rate;
    thread::sleep(Duration::from_secs_f32(seconds));
    stream.stop();
    let samples = sink.take();
    Ok(Capture { samples, rate })
}
