//! Linux system audio through the monitor of the default PipeWire/PulseAudio
//! sink. `parec` resamples the monitor to mono 48 kHz float samples on stdout.

use super::{Capture, Permission, SampleSink, AUDIO_RATE};
use crate::tr;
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
    sink: Option<String>,
}

impl Stream {
    pub fn stop(mut self) {
        self.teardown();
    }

    /// True when `parec` exited or the default output sink changed, since
    /// `@DEFAULT_MONITOR@` was resolved when the process started.
    pub fn is_stale(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(_)) = child.try_wait() {
                self.child = None;
                return true;
            }
        }
        if let Some(new) = default_sink() {
            match self.sink.as_deref() {
                Some(old) if old != new => return true,
                None => self.sink = Some(new),
                _ => {}
            }
        }
        false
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

fn default_sink() -> Option<String> {
    let output = Command::new("pactl")
        .arg("get-default-sink")
        .output()
        .ok()?;
    if output.status.success() {
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    let output = Command::new("pactl").arg("info").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Default Sink:") {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

fn spawn(sink: SampleSink) -> Result<Stream> {
    let default_sink_name = default_sink();
    let mut child = parec_command()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context(tr!("System audio isn't available: `parec` is required (install pulseaudio-utils or pipewire-pulse)."))?;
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
        sink: default_sink_name,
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
        .context(tr!("System audio isn't available: `parec` is required (install pulseaudio-utils or pipewire-pulse)."))?;
    std::thread::sleep(Duration::from_millis(250));
    if let Some(status) = child.try_wait()? {
        let mut stderr = String::new();
        if let Some(mut pipe) = child.stderr.take() {
            let _ = pipe.read_to_string(&mut stderr);
        }
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            anyhow!(
                "{}",
                tr!(
                    "System audio isn't available: the default audio monitor couldn't be opened (parec exited with {status}).",
                    status = status
                )
            )
        } else {
            anyhow!(
                "{}",
                tr!("System audio isn't available: {detail}", detail = detail)
            )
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
