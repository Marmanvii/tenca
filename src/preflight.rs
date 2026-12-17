//! What has to be true before a session starts, checked in the background.

use crate::audio;
use anyhow::{anyhow, Result};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
pub const AUDIO_SETTINGS: Option<&str> = Some(
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
);
#[cfg(target_os = "macos")]
pub const MIC_SETTINGS: Option<&str> = Some(
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
);
#[cfg(not(target_os = "macos"))]
pub const AUDIO_SETTINGS: Option<&str> = None;
#[cfg(not(target_os = "macos"))]
pub const MIC_SETTINGS: Option<&str> = None;

pub struct Report {
    pub bridge: Option<String>,
    pub audio: Option<String>,
    pub mic: Option<String>,
    pub settings: Option<&'static str>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.bridge.is_none() && self.audio.is_none() && self.mic.is_none()
    }

    pub fn summary(&self) -> String {
        if let Some(reason) = &self.bridge {
            return format!("The endpoint did not answer. {reason}");
        }
        if let Some(reason) = &self.audio {
            return if crate::platform::MACOS {
                format!("System audio is blocked. {reason}")
            } else {
                format!("System audio is not available. {reason}")
            };
        }
        if let Some(reason) = &self.mic {
            return format!("The microphone is not sending audio. {reason}");
        }
        "Ready".to_string()
    }

    pub fn fix(&self) -> Option<&'static str> {
        self.settings
    }
}

fn bridge_ok(base: &str) -> Result<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .timeout_connect(Some(Duration::from_secs(2)))
        .build()
        .into();
    agent
        .get(&format!("{}/models", base.trim_end_matches('/')))
        .call()
        .map(|_| ())
        .map_err(|err| anyhow!("{err}"))
}

fn system_audio_ok() -> Result<()> {
    crate::system::probe()
}

fn mic_ok() -> Result<()> {
    let sink = Arc::new(Mutex::new(Vec::new()));
    let (mic, _) = audio::open_mic(sink.clone())?;
    mic.play()?;
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut checked = 0usize;
    let mut peak = 0.0f32;
    loop {
        {
            let samples = sink.lock().unwrap();
            if samples.len() > checked {
                for sample in &samples[checked..] {
                    peak = peak.max(sample.abs());
                }
                checked = samples.len();
            }
        }
        if peak >= 1e-4 {
            return Ok(());
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(anyhow!("No signal arrived. Check the input device."))
}

fn log(line: &str) {
    let dir = crate::platform::support_dir();
    let _ = std::fs::create_dir_all(&dir);
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("log.txt"))
    {
        let _ = writeln!(file, "{line}");
    }
}

fn check_audio_and_mic(report: &mut Report) {
    if let Err(err) = system_audio_ok() {
        log(&format!("preflight audio failed: {err:#}"));
        report.audio = Some(err.to_string());
        report.settings = AUDIO_SETTINGS;
        return;
    }
    log("preflight audio ok");
    if let Err(err) = mic_ok() {
        log(&format!("preflight mic failed: {err:#}"));
        report.mic = Some(err.to_string());
        report.settings = MIC_SETTINGS;
    }
}

fn run_check(check: impl FnOnce() -> Result<()>) -> Report {
    let mut report = Report {
        bridge: check().err().map(|err| err.to_string()),
        audio: None,
        mic: None,
        settings: None,
    };
    log(&format!("preflight bridge={:?}", report.bridge));
    if report.bridge.is_some() {
        return report;
    }
    check_audio_and_mic(&mut report);
    report
}

pub fn run(base: &str) -> Report {
    run_check(|| bridge_ok(base))
}

pub fn run_remote(base: &str, remote: &crate::config::RemoteConfig) -> Report {
    run_check(|| crate::remote::check(base, remote))
}

/// Permission checks without requiring the transcription endpoint to be up.
pub fn permissions() -> Report {
    let mut report = Report {
        bridge: None,
        audio: None,
        mic: None,
        settings: None,
    };
    check_audio_and_mic(&mut report);
    report
}
