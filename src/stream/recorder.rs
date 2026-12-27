use crate::tr;
use super::*;

#[derive(Clone, Debug)]
pub struct Line {
    pub channel: usize,
    pub at: f64,
    pub speaker: Option<usize>,
    pub text: String,
}

pub struct Segment {
    pub(super) channel: usize,
    pub(super) at: f64,
    pub(super) samples: Vec<f32>,
    pub(super) rate: u32,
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

pub(super) struct Recorder {
    writer: hound::WavWriter<std::io::BufWriter<std::fs::File>>,
    mic: Option<audio::StreamResampler>,
    sys: Option<audio::StreamResampler>,
    mic_pending: Vec<f32>,
    sys_pending: Vec<f32>,
}

impl Recorder {
    pub(super) fn create(path: &Path) -> Result<Self> {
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
                "{}",
                tr!(
                    "Couldn't create the meeting recording at {path}: {reason}.",
                    path = path.display(),
                    reason = errors::io_problem(&io)
                )
            ),
            other => anyhow!(
                "{}",
                tr!(
                    "Couldn't create the meeting recording at {path}: {error}.",
                    path = path.display(),
                    error = other
                )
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

    pub(super) fn set_rates(&mut self, mic: u32, sys: u32) {
        self.mic = Some(audio::StreamResampler::new(mic, 16_000));
        self.sys = Some(audio::StreamResampler::new(sys, 16_000));
    }

    pub(super) fn set_sys_rate(&mut self, rate: u32) {
        self.sys = Some(audio::StreamResampler::new(rate, 16_000));
    }

    pub(super) fn push(&mut self, mic: &[f32], sys: &[f32]) -> Result<()> {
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

    pub(super) fn flush_pending(&mut self) -> Result<()> {
        let frames = self.mic_pending.len().max(self.sys_pending.len());
        if frames == 0 {
            return Ok(());
        }
        write_frames(&mut self.writer, &self.mic_pending, &self.sys_pending)?;
        self.mic_pending.clear();
        self.sys_pending.clear();
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<()> {
        self.flush_pending()?;
        self.writer.finalize()?;
        Ok(())
    }
}

#[derive(Clone)]
pub struct Handle {
    pub(super) stop: Arc<AtomicBool>,
    pub(super) cancel: Arc<AtomicBool>,
    pub(super) level: Arc<AtomicU32>,
    pub(super) system_level: Arc<AtomicU32>,
    pub(super) heard_signal: Arc<AtomicBool>,
    pub(super) done: Arc<AtomicBool>,
    pub(super) pending: Arc<AtomicUsize>,
    pub(super) inflight: Arc<AtomicUsize>,
    pub(super) echo_ranges: Arc<Mutex<Vec<(f64, f64)>>>,
    pub(super) error: Arc<Mutex<Option<String>>>,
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

    /// Peak of the last system-audio chunk, 0.0 to 1.0.
    pub fn system_level(&self) -> f32 {
        f32::from_bits(self.system_level.load(Ordering::Relaxed))
    }

    /// Whether any microphone chunk has reached the signal threshold.
    pub fn heard_signal(&self) -> bool {
        self.heard_signal.load(Ordering::Relaxed)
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
