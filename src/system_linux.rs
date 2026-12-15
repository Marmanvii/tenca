//! Linux system audio through the monitor of the default PipeWire/PulseAudio
//! sink. `parec` resamples the monitor to mono 48 kHz float samples on stdout.

use super::{Capture, Permission, SampleSink, AUDIO_RATE};
use anyhow::{anyhow, Context, Result};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

const MONITOR: &str = "@DEFAULT_MONITOR@";

/// The running `parec` process. Dropping it kills the capture.
pub struct Stream {
    child: Option<Child>,
    pub rate: u32,
}

impl Stream {
    pub fn stop(mut self) {
        self.teardown();
    }

    fn teardown(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.teardown();
    }
}

fn parec_command() -> Command {
    let mut command = Command::new("parec");
    command.args([
        "--device",
        MONITOR,
        "--format",
        "float32le",
        "--rate",
        "48000",
        "--channels",
        "1",
        "--raw",
        "--latency-msec",
        "20",
        "--client-name",
        "tenca",
    ]);
    command
}

fn spawn(sink: SampleSink) -> Result<Stream> {
    let mut child = parec_command()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("parec is required for system audio (install pulseaudio-utils or pipewire-pulse)")?;
    let mut stdout = child.stdout.take().expect("parec stdout");

    thread::spawn(move || {
        let mut buf = [0u8; 8192];
        let mut carry: Vec<u8> = Vec::new();
        loop {
            match stdout.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    carry.extend_from_slice(&buf[..read]);
                    let usable = carry.len() - carry.len() % 4;
                    if usable == 0 {
                        continue;
                    }
                    let samples: Vec<f32> = carry[..usable]
                        .chunks_exact(4)
                        .map(|bytes| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
                        .collect();
                    sink.extend(&samples);
                    carry.drain(..usable);
                }
            }
        }
    });

    Ok(Stream {
        child: Some(child),
        rate: AUDIO_RATE,
    })
}

pub fn start(sink: SampleSink) -> Result<Stream> {
    spawn(sink)
}

/// Linux has no per-app audio permission. The monitor source is always
/// available when PipeWire or PulseAudio is running.
pub fn permission() -> Permission {
    Permission::Authorized
}

pub fn microphone_permission() -> Permission {
    Permission::Authorized
}

/// Starts a short capture to learn whether the monitor can be opened and fed.
pub fn probe() -> Result<()> {
    let mut child = parec_command()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("parec is required for system audio (install pulseaudio-utils or pipewire-pulse)")?;
    std::thread::sleep(Duration::from_millis(250));
    if let Some(status) = child.try_wait()? {
        let mut stderr = String::new();
        if let Some(mut pipe) = child.stderr.take() {
            let _ = pipe.read_to_string(&mut stderr);
        }
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            anyhow!("Could not open the default audio monitor (parec exited with {status}).")
        } else {
            anyhow!("Could not open the default audio monitor: {detail}")
        });
    }
    let _ = child.kill();
    let _ = child.wait();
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
