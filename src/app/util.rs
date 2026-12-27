//! Small pure helpers shared by the app and view modules.

use std::time::Instant;
use tenca::engine::{DownloadState, EngineStatus};
use tenca::session;
use tenca::uninstall;
use tenca::tr;

pub(crate) fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    if total >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            total / 3600,
            (total % 3600) / 60,
            total % 60
        )
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

pub(crate) fn when(name: &str) -> String {
    let months = [
        tr!("Jan"),
        tr!("Feb"),
        tr!("Mar"),
        tr!("Apr"),
        tr!("May"),
        tr!("Jun"),
        tr!("Jul"),
        tr!("Aug"),
        tr!("Sep"),
        tr!("Oct"),
        tr!("Nov"),
        tr!("Dec"),
    ];
    let parts: Vec<&str> = name.split('-').collect();
    if parts.len() >= 4 {
        let month = parts[1]
            .parse::<usize>()
            .ok()
            .and_then(|m| months.get(m.wrapping_sub(1)));
        let time = parts[3];
        if let (Some(month), true) = (month, time.len() >= 4) {
            let clock = format!("{}:{}", &time[0..2], &time[2..4]);
            return tr!(
                "{month} {day}, {time}",
                month = month,
                day = parts[2],
                time = clock
            );
        }
    }
    name.to_string()
}

pub(crate) fn title_of(entry: &session::Entry) -> String {
    if entry.title.is_empty() {
        entry.name.clone()
    } else {
        entry.title.clone()
    }
}

pub(crate) struct DownloadRate {
    pub(crate) last_bytes: u64,
    pub(crate) last_at: Option<Instant>,
    pub(crate) speed: f64,
}

impl DownloadRate {
    pub(crate) fn starting(now: Instant) -> Self {
        Self {
            last_bytes: 0,
            last_at: Some(now),
            speed: 0.0,
        }
    }

    pub(crate) fn tracking(bytes: u64, now: Instant) -> Self {
        Self {
            last_bytes: bytes,
            last_at: Some(now),
            speed: 0.0,
        }
    }

    pub(crate) fn observe(&mut self, downloaded: u64, now: Instant) -> f64 {
        let Some(last_at) = self.last_at else {
            self.last_at = Some(now);
            self.last_bytes = downloaded;
            return 0.0;
        };
        if downloaded < self.last_bytes {
            self.last_bytes = downloaded;
            self.last_at = Some(now);
            self.speed = 0.0;
        } else if downloaded > self.last_bytes {
            let dt = now.duration_since(last_at).as_secs_f64();
            if dt >= 0.05 {
                let instant = (downloaded - self.last_bytes) as f64 / dt;
                self.speed = if self.speed <= 0.0 {
                    instant
                } else {
                    self.speed * 0.7 + instant * 0.3
                };
                self.last_bytes = downloaded;
                self.last_at = Some(now);
            }
        } else if self.speed <= 0.0 {
            self.last_at = Some(now);
        } else if now.duration_since(last_at).as_secs_f64() > 4.0 {
            self.speed = 0.0;
            self.last_at = Some(now);
        }
        self.speed
    }
}

pub(crate) fn speed_text(bytes_per_second: f64) -> Option<String> {
    if !bytes_per_second.is_finite() || bytes_per_second < 1.0 {
        return None;
    }
    Some(format!(
        "{}/s",
        uninstall::human_size(bytes_per_second.round() as u64)
    ))
}

pub(crate) fn span_text(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds % 3600) / 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

pub(crate) fn download_status(download: &DownloadState, speed: f64, include_file: bool) -> String {
    if download.total == 0 {
        return tr!("Preparing download…");
    }
    let mut text = format!(
        "{} ({:.0}%)",
        download.bytes_label(),
        download.fraction() * 100.0
    );
    if let Some(rate) = speed_text(speed) {
        text.push_str(", ");
        text.push_str(&rate);
        if download.total > download.downloaded {
            let remaining = download.total - download.downloaded;
            let seconds = (remaining as f64 / speed).ceil() as u64;
            text.push_str(", ");
            text.push_str(&tr!(
                "{time} left",
                time = span_text(seconds)
            ));
        }
    }
    if include_file && !download.file.is_empty() {
        text.push_str(", ");
        text.push_str(&download.file);
    }
    text
}

pub(crate) fn engine_notice(status: &EngineStatus, speed: f64) -> (String, Option<f32>) {
    if let Some(error) = &status.error {
        let message = if error.starts_with(&tr!("Local engine").as_str())
            || error.starts_with(&tr!("The local engine").as_str())
            || error.starts_with(&tr!("Couldn't start the local engine").as_str())
            || error.starts_with("llama.cpp")
            || error.starts_with(&tr!("Download ").as_str())
            || error.starts_with(&tr!("Choose a model").as_str())
        {
            error.clone()
        } else {
            tr!("Local engine: {error}", error = error)
        };
        return (message, None);
    }
    if let Some(download) = &status.download {
        return (
            tr!(
                "Local engine: downloading model, {status}",
                status = download_status(download, speed, false)
            ),
            Some(download.fraction()),
        );
    }
    if status.phase.is_empty() {
        (
            tr!("Checking the endpoint, permissions and input…"),
            None,
        )
    } else {
        (tr!("Local engine: {phase}", phase = status.phase), None)
    }
}
