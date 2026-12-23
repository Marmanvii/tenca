//! Version check and self-update against GitHub releases. Requests go through
//! curl, available on macOS, Linux and Windows 10+.

mod apply;
mod check;
mod download;
mod windows;
#[cfg(test)]
mod tests;

pub use apply::apply;
pub use check::check;
pub use download::download;

use crate::errors;
use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const REPO: &str = "Marmanvii/tenca";
#[allow(dead_code)]
const MACOS_ASSET: &str = "Tenca-macos-arm64.zip";
#[allow(dead_code)]
const WINDOWS_ZIP_ASSET: &str = "Tenca-windows-x86_64.zip";
#[cfg(target_os = "linux")]
const LINUX_TARBALL_ASSET: &str = "Tenca-linux-x86_64.tar.gz";
#[cfg(target_os = "linux")]
const LINUX_APPIMAGE_ASSET: &str = "Tenca-linux-x86_64.AppImage";

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub asset: String,
    pub asset_name: String,
    pub sums: String,
    pub page: String,
}

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// How often automatic update checks contact GitHub.
pub const AUTO_CHECK_INTERVAL: i64 = 24 * 60 * 60;

pub fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

pub fn auto_check_due(last_checked: Option<i64>, now: i64) -> bool {
    last_checked.map_or(true, |last| now.saturating_sub(last) >= AUTO_CHECK_INTERVAL)
}

/// Self-update supports macOS app bundles, Linux binaries or AppImages and
/// Windows folders containing `tenca.exe`.
pub fn supported() -> bool {
    cfg!(any(
        target_os = "macos",
        target_os = "linux",
        target_os = "windows"
    ))
}

/// Compare `major.minor.patch`, ignoring any pre-release suffix.
pub fn is_newer(current: &str, remote: &str) -> bool {
    match (parse(current), parse(remote)) {
        (Some(current), Some(remote)) => remote > current,
        _ => false,
    }
}

pub(super) fn parse(version: &str) -> Option<(u32, u32, u32)> {
    let core = version
        .trim()
        .trim_start_matches('v')
        .split(['-', '+'])
        .next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u32>().ok());
    Some((
        parts.next()??,
        parts.next().unwrap_or(Some(0))?,
        parts.next().unwrap_or(Some(0))?,
    ))
}
