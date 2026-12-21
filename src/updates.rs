//! Version check and self-update against GitHub releases. Requests go through
//! `curl`, available on macOS, Linux and Windows 10+.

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

fn target_asset() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        MACOS_ASSET
    }
    #[cfg(target_os = "linux")]
    {
        if appimage_path().is_some() {
            LINUX_APPIMAGE_ASSET
        } else {
            LINUX_TARBALL_ASSET
        }
    }
    #[cfg(target_os = "windows")]
    {
        WINDOWS_ZIP_ASSET
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        MACOS_ASSET
    }
}

#[cfg(target_os = "linux")]
fn appimage_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// `Some` only when the published tag is newer than the running build.
pub fn check() -> Result<Option<Release>> {
    anyhow::ensure!(supported(), "Automatic updates aren't available in this build.");
    let json = latest_json()?;
    let Some(release) = release_from(&json, target_asset())? else {
        return Ok(None);
    };
    if !is_newer(current(), &release.version) {
        return Ok(None);
    }
    Ok(Some(release))
}

fn latest_json() -> Result<serde_json::Value> {
    let body = curl(&format!(
        "https://api.github.com/repos/{REPO}/releases/latest"
    ))?;
    serde_json::from_slice(&body)
        .map_err(|_| anyhow!("GitHub's response couldn't be read. Try again in a moment."))
}

fn checked_asset_name(name: &str) -> Result<&str> {
    anyhow::ensure!(
        !name.is_empty()
            && !name.contains('/')
            && !name.contains('\\')
            && name != "."
            && name != "..",
        "The release has an invalid update file name."
    );
    Ok(name)
}

fn release_from(json: &serde_json::Value, asset_name: &str) -> Result<Option<Release>> {
    let Some(tag) = json["tag_name"].as_str() else {
        return Ok(None);
    };
    let asset_name = checked_asset_name(asset_name)?;
    let version = tag.trim_start_matches('v').to_string();
    let asset_url = |name: &str| {
        json["assets"]
            .as_array()
            .and_then(|assets| {
                assets
                    .iter()
                    .find(|asset| asset["name"].as_str() == Some(name))
            })
            .and_then(|asset| asset["browser_download_url"].as_str())
            .map(str::to_string)
    };
    Ok(Some(Release {
        asset: asset_url(asset_name)
            .ok_or_else(|| {
                anyhow!(
                    "This release doesn't include {asset_name} yet. Try again once publishing finishes."
                )
            })?,
        asset_name: asset_name.to_string(),
        sums: asset_url("sha256sums.txt").ok_or_else(|| {
            anyhow!("This release is missing its checksum file. Try again once publishing finishes.")
        })?,
        page: json["html_url"].as_str().unwrap_or_default().to_string(),
        version,
    }))
}

fn expected_checksum(sums: &str, asset_name: &str) -> Result<String> {
    sums.lines()
        .find_map(|line| {
            let (hash, name) = line.split_once("  ")?;
            (name.trim() == asset_name).then(|| hash.trim().to_ascii_lowercase())
        })
        .ok_or_else(|| {
            anyhow!(
                "The release checksum file doesn't list {asset_name}. Try again once publishing finishes."
            )
        })
}

fn sha256_file(path: &Path) -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        let output = Command::new("certutil")
            .args(["-hashfile"])
            .arg(path)
            .arg("SHA256")
            .output()
            .context("certutil is required to verify updates. Install it and try again.")?;
        anyhow::ensure!(
            output.status.success(),
            "certutil couldn't hash the update."
        );
        let text = String::from_utf8_lossy(&output.stdout);
        return certutil_sha256(&text)
            .ok_or_else(|| anyhow!("certutil couldn't read the update's SHA-256 hash."));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
            &[("shasum", &["-a", "256"]), ("sha256sum", &[])]
        } else {
            &[("sha256sum", &[]), ("shasum", &["-a", "256"])]
        };
        for (program, args) in candidates {
            let Ok(output) = Command::new(program).args(*args).arg(path).output() else {
                continue;
            };
            if !output.status.success() {
                continue;
            }
            let hash = String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if !hash.is_empty() {
                return Ok(hash);
            }
        }
        Err(anyhow!(
            "Couldn't verify the update because sha256sum or shasum isn't installed."
        ))
    }
}

#[cfg(any(target_os = "windows", test))]
fn certutil_sha256(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let compact: String = line.chars().filter(|ch| !ch.is_whitespace()).collect();
        (compact.len() == 64 && compact.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| compact.to_ascii_lowercase())
    })
}

/// Download the archive and check it against the release checksum list.
pub fn download(release: &Release) -> Result<PathBuf> {
    anyhow::ensure!(supported(), "Automatic updates aren't available in this build.");
    let asset_name = checked_asset_name(&release.asset_name)?;
    let dir = std::env::temp_dir().join(format!("tenca-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|err| {
        anyhow!(
            "Couldn't prepare the update folder: {}.",
            errors::io_problem(&err)
        )
    })?;
    let archive = dir.join(asset_name);

    let archive_bytes = curl(&release.asset)?;
    std::fs::write(&archive, archive_bytes).map_err(|err| {
        anyhow!(
            "Couldn't save the update download: {}.",
            errors::io_problem(&err)
        )
    })?;
    let sums_bytes = curl(&release.sums)?;
    let sums = String::from_utf8(sums_bytes)
        .map_err(|_| anyhow!("The release checksum file couldn't be read."))?;
    let expected = expected_checksum(&sums, asset_name)?;
    let actual = sha256_file(&archive)?;
    anyhow::ensure!(
        actual == expected,
        "The downloaded update failed verification and wasn't installed. Try again."
    );
    Ok(archive)
}

/// Replace the installed copy and reopen it once this process is gone.
pub fn apply(archive: &Path) -> Result<()> {
    anyhow::ensure!(supported(), "Automatic updates aren't available in this build.");
    #[cfg(target_os = "macos")]
    {
        let bundle =
            crate::uninstall::bundle_path().ok_or_else(|| {
                anyhow!("Tenca isn't running from an app bundle, so it can't update itself.")
            })?;
        apply_to(archive, &bundle, true)
    }
    #[cfg(target_os = "linux")]
    {
        apply_linux(archive)
    }
    #[cfg(target_os = "windows")]
    {
        apply_windows(archive)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = archive;
        Err(anyhow!("Automatic updates aren't available in this build."))
    }
}

#[cfg(target_os = "macos")]
fn apply_to(archive: &Path, bundle: &Path, relaunch: bool) -> Result<()> {
    let parent = bundle
        .parent()
        .ok_or_else(|| anyhow!("Tenca couldn't locate its app bundle folder."))?;
    let mut script = format!(
        "sleep 1; rm -rf {bundle}; ditto -x -k {archive} {parent}; \
         xattr -dr com.apple.quarantine {bundle}",
        bundle = quote(bundle),
        archive = quote(archive),
        parent = quote(parent),
    );
    if relaunch {
        script.push_str(&format!("; open {}", quote(bundle)));
    }
    spawn(&script)
}

#[cfg(target_os = "linux")]
fn apply_linux(archive: &Path) -> Result<()> {
    let name = archive
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name == LINUX_APPIMAGE_ASSET {
        let appimage = appimage_path()
            .ok_or_else(|| anyhow!("cannot replace the AppImage because APPIMAGE is not set"))?;
        stage_and_replace(archive, &appimage, true)
    } else if name == LINUX_TARBALL_ASSET {
        let exe = std::env::current_exe().context("could not locate the running Tenca binary")?;
        apply_binary_archive(archive, &exe)
    } else {
        Err(anyhow!(
            "The update file doesn't match this Linux installation: {name}."
        ))
    }
}

#[cfg(target_os = "linux")]
fn apply_binary_archive(archive: &Path, exe: &Path) -> Result<()> {
    apply_binary_archive_to(archive, exe, true)
}

#[cfg(target_os = "linux")]
fn apply_binary_archive_to(archive: &Path, exe: &Path, relaunch: bool) -> Result<()> {
    let work = std::env::temp_dir().join(format!("tenca-update-{}-unpack", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|err| {
        anyhow!(
            "Couldn't prepare the update folder: {}.",
            errors::io_problem(&err)
        )
    })?;
    let result = (|| -> Result<()> {
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(archive)
            .arg("-C")
            .arg(&work)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .context("tar is required to unpack Linux updates. Install tar and try again.")?;
        anyhow::ensure!(
            status.success(),
            "The update archive couldn't be unpacked."
        );
        let binary = find_update_binary(&work)
            .ok_or_else(|| anyhow!("The update archive doesn't contain the Tenca binary."))?;
        stage_and_replace(&binary, exe, relaunch)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[cfg(target_os = "linux")]
fn find_update_binary(root: &Path) -> Option<PathBuf> {
    let expected = root.join("Tenca-linux-x86_64").join("tenca");
    if expected.is_file() {
        return Some(expected);
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|name| name == "tenca") {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn stage_and_replace(source: &Path, target: &Path, relaunch: bool) -> Result<()> {
    let target = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    let parent = target
        .parent()
        .ok_or_else(|| {
            anyhow!(
                "Tenca couldn't locate the folder for its binary at {}.",
                target.display()
            )
        })?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("tenca");
    let staged = parent.join(format!(".{name}.update-{}", std::process::id()));
    let _ = std::fs::remove_file(&staged);
    if let Err(err) = std::fs::copy(source, &staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(anyhow!(
            "Couldn't replace {}: {err}. If Tenca is installed system-wide, update it with sudo or reinstall.",
            target.display()
        ));
    }
    if let Err(err) = set_executable(&staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(anyhow!("Couldn't mark the update executable: {err}."));
    }
    let mut script = format!("sleep 1; mv -f {} {}", quote(&staged), quote(&target));
    if relaunch {
        script.push_str(&format!("; exec {}", quote(&target)));
    }
    if let Err(err) = spawn(&script) {
        let _ = std::fs::remove_file(&staged);
        return Err(err);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn set_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions)
}

#[cfg(target_os = "windows")]
fn apply_windows(archive: &Path) -> Result<()> {
    let name = archive
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    anyhow::ensure!(
        name == WINDOWS_ZIP_ASSET,
        "unexpected Windows update asset: {name}"
    );
    let exe = std::env::current_exe().context("could not locate the running Tenca binary")?;
    let install = exe
        .parent()
        .ok_or_else(|| anyhow!("{} has no parent directory", exe.display()))?;
    let probe = install.join(format!(".tenca-update-probe-{}", std::process::id()));
    std::fs::write(&probe, b"").map_err(|err| {
        anyhow!(
            "could not write to {}: {err}. Move Tenca to a folder you own or run it with permission to update.",
            install.display()
        )
    })?;
    let _ = std::fs::remove_file(&probe);
    apply_windows_archive_to(archive, install, &exe, std::process::id(), true).map(|_| ())
}

#[cfg(target_os = "windows")]
fn apply_windows_archive_to(
    archive: &Path,
    install: &Path,
    exe: &Path,
    wait_pid: u32,
    relaunch: bool,
) -> Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_UPDATE: AtomicU64 = AtomicU64::new(0);
    let serial = NEXT_UPDATE.fetch_add(1, Ordering::Relaxed);
    let work = std::env::temp_dir().join(format!(
        "tenca-update-{}-{}-windows",
        std::process::id(),
        serial
    ));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).context("could not create update directory")?;
    let result = (|| -> Result<PathBuf> {
        let payload = stage_windows_payload(archive, &work)?;
        let log = crate::platform::support_dir().join("update.log");
        let script_path = work.join("update.ps1");
        let script = windows_update_script(&payload, install, exe, &work, wait_pid, relaunch, &log);
        std::fs::write(&script_path, format!("\u{feff}{script}"))
            .context("could not write update script")?;
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
            ])
            .arg(&script_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("could not start the Windows update helper")?;
        Ok(script_path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&work);
    }
    result
}

#[cfg(target_os = "windows")]
fn stage_windows_payload(archive: &Path, work: &Path) -> Result<PathBuf> {
    let extract = work.join("extract");
    std::fs::create_dir_all(work).context("could not create update directory")?;
    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "Add-Type -AssemblyName System.IO.Compression.FileSystem; [System.IO.Compression.ZipFile]::ExtractToDirectory($env:TENCA_UPDATE_ARCHIVE, $env:TENCA_UPDATE_EXTRACT)",
        ])
        .env("TENCA_UPDATE_ARCHIVE", archive)
        .env("TENCA_UPDATE_EXTRACT", &extract)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .context("PowerShell is required to unpack Windows updates")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!(
            "could not unpack the Windows update archive: {}",
            stderr.trim()
        ));
    }
    let binary = find_windows_update_binary(&extract)
        .ok_or_else(|| anyhow!("tenca.exe missing from the update archive"))?;
    binary
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| anyhow!("update payload has no directory"))
}

#[cfg(target_os = "windows")]
fn find_windows_update_binary(root: &Path) -> Option<PathBuf> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("tenca.exe"))
            {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
fn quote_powershell(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

#[cfg(any(target_os = "windows", test))]
fn windows_update_script(
    payload: &Path,
    install: &Path,
    exe: &Path,
    work: &Path,
    wait_pid: u32,
    relaunch: bool,
    log: &Path,
) -> String {
    let relaunch = if relaunch { "$true" } else { "$false" };
    format!(
        r#"$ErrorActionPreference = 'Stop'
$payload = {payload}
$target = {target}
$exe = {exe}
$work = {work}
$log = {log}
$waitPid = {wait_pid}
$relaunch = {relaunch}
if ($waitPid -gt 0) {{
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Process -Id $waitPid -ErrorAction SilentlyContinue) -and ((Get-Date) -lt $deadline)) {{
        Start-Sleep -Milliseconds 200
    }}
}}
try {{
    $deadline = (Get-Date).AddSeconds(30)
    while ($true) {{
        try {{
            foreach ($item in Get-ChildItem -LiteralPath $payload -File -Force) {{
                Copy-Item -LiteralPath $item.FullName -Destination $target -Force
            }}
            break
        }} catch {{
            if ((Get-Date) -ge $deadline) {{ throw }}
            Start-Sleep -Milliseconds 250
        }}
    }}
    if ($relaunch) {{
        Start-Process -FilePath $exe -WorkingDirectory $target
    }}
}} catch {{
    try {{
        $dir = Split-Path -Parent $log
        if (!(Test-Path -LiteralPath $dir)) {{ New-Item -ItemType Directory -Path $dir -Force | Out-Null }}
        Add-Content -LiteralPath $log -Value ("Windows update failed: " + $_.Exception.Message)
    }} catch {{}}
    if ($relaunch) {{
        try {{
            if (Test-Path -LiteralPath $exe) {{
                Start-Process -FilePath $exe -WorkingDirectory $target
            }}
        }} catch {{}}
    }}
}}
Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
"#,
        payload = quote_powershell(payload),
        target = quote_powershell(install),
        exe = quote_powershell(exe),
        work = quote_powershell(work),
        log = quote_powershell(log),
    )
}

fn curl(url: &str) -> Result<Vec<u8>> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "300",
            "-H",
            "Accept: application/vnd.github+json",
        ])
        .arg(url)
        .stderr(Stdio::null())
        .output()
        .context("curl is required to check for updates. Install curl and try again.")?;
    anyhow::ensure!(
        out.status.success(),
        "Couldn't reach GitHub. Check your internet connection and try again."
    );
    Ok(out.stdout)
}

#[cfg(not(target_os = "windows"))]
fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(not(target_os = "windows"))]
fn spawn(script: &str) -> Result<()> {
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// Compare `major.minor.patch`, ignoring any pre-release suffix.
pub fn is_newer(current: &str, remote: &str) -> bool {
    match (parse(current), parse(remote)) {
        (Some(current), Some(remote)) => remote > current,
        _ => false,
    }
}

fn parse(version: &str) -> Option<(u32, u32, u32)> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_checks_are_daily() {
        assert!(auto_check_due(None, 1_000));
        assert!(!auto_check_due(Some(1_000), 1_000 + AUTO_CHECK_INTERVAL - 1));
        assert!(auto_check_due(Some(1_000), 1_000 + AUTO_CHECK_INTERVAL));
        assert!(auto_check_due(Some(1_000), 1_000 + AUTO_CHECK_INTERVAL * 2));
    }

    #[test]
    fn newer_versions_win() {
        assert!(is_newer("0.1.8", "0.1.9"));
        assert!(is_newer("0.1.9", "0.2.0"));
        assert!(is_newer("0.9.9", "1.0.0"));
        assert!(is_newer("1.0.0", "1.0.1-beta.1"));
        assert!(is_newer("1.2", "1.2.1"));
    }

    #[test]
    fn nothing_to_do_when_equal_or_older() {
        assert!(!is_newer("0.1.9", "0.1.9"));
        assert!(!is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("1.0.0", "1.0.0-rc1"));
        assert!(!is_newer("0.1.8", "not-a-version"));
    }

    #[test]
    fn the_tag_prefix_is_ignored() {
        assert_eq!(parse("v0.1.9"), Some((0, 1, 9)));
        assert_eq!(parse("1.2"), Some((1, 2, 0)));
        assert_eq!(parse("junk"), None);
    }

    #[test]
    fn release_picks_the_macos_asset() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{
                "tag_name": "v0.2.0",
                "html_url": "https://github.com/Marmanvii/tenca/releases/tag/v0.2.0",
                "assets": [
                    {"name": "sha256sums.txt", "browser_download_url": "https://example.test/sums"},
                    {"name": "Tenca-macos-arm64.zip", "browser_download_url": "https://example.test/app"}
                ]
            }"#,
        )
        .unwrap();
        let release = release_from(&json, MACOS_ASSET).unwrap().unwrap();
        assert_eq!(release.version, "0.2.0");
        assert_eq!(release.asset, "https://example.test/app");
        assert_eq!(release.asset_name, "Tenca-macos-arm64.zip");
        assert_eq!(release.sums, "https://example.test/sums");
    }

    #[test]
    fn release_picks_the_requested_linux_asset() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{
                "tag_name": "v0.6.4",
                "html_url": "https://github.com/Marmanvii/tenca/releases/tag/v0.6.4",
                "assets": [
                    {"name": "sha256sums.txt", "browser_download_url": "https://example.test/sums"},
                    {"name": "Tenca-linux-x86_64.tar.gz", "browser_download_url": "https://example.test/tar"},
                    {"name": "Tenca-linux-x86_64.AppImage", "browser_download_url": "https://example.test/appimage"}
                ]
            }"#,
        )
        .unwrap();
        let tarball = release_from(&json, "Tenca-linux-x86_64.tar.gz")
            .unwrap()
            .unwrap();
        assert_eq!(tarball.version, "0.6.4");
        assert_eq!(tarball.asset, "https://example.test/tar");
        assert_eq!(tarball.asset_name, "Tenca-linux-x86_64.tar.gz");

        let appimage = release_from(&json, "Tenca-linux-x86_64.AppImage")
            .unwrap()
            .unwrap();
        assert_eq!(appimage.asset, "https://example.test/appimage");
        assert_eq!(appimage.asset_name, "Tenca-linux-x86_64.AppImage");
    }

    #[test]
    fn release_picks_the_windows_asset() {
        let json: serde_json::Value = serde_json::from_str(
            r#"{
                "tag_name": "v0.8.0",
                "html_url": "https://github.com/Marmanvii/tenca/releases/tag/v0.8.0",
                "assets": [
                    {"name": "sha256sums.txt", "browser_download_url": "https://example.test/sums"},
                    {"name": "Tenca-windows-x86_64.zip", "browser_download_url": "https://example.test/win"}
                ]
            }"#,
        )
        .unwrap();
        let release = release_from(&json, WINDOWS_ZIP_ASSET).unwrap().unwrap();
        assert_eq!(release.version, "0.8.0");
        assert_eq!(release.asset, "https://example.test/win");
        assert_eq!(release.asset_name, "Tenca-windows-x86_64.zip");
        assert_eq!(release.sums, "https://example.test/sums");
    }

    #[test]
    fn windows_update_script_quotes_paths_and_waits() {
        let script = windows_update_script(
            Path::new(r"C:\tmp\payload"),
            Path::new(r"C:\Users\A B\Tenca's app"),
            Path::new(r"C:\Users\A B\Tenca's app\tenca.exe"),
            Path::new(r"C:\tmp\work"),
            4242,
            true,
            Path::new(r"C:\log\update.log"),
        );
        assert!(script.contains("$target = 'C:\\Users\\A B\\Tenca''s app'"));
        assert!(script.contains("$waitPid = 4242"));
        assert!(script.contains("$relaunch = $true"));
        assert!(script.contains("Get-Process -Id $waitPid"));
        assert!(
            script.contains("Copy-Item -LiteralPath $item.FullName -Destination $target -Force")
        );
        assert!(script.contains("Start-Process -FilePath $exe -WorkingDirectory $target"));
    }

    #[test]
    fn certutil_output_is_parsed() {
        let spaced = "SHA256 hash of file C:\\tmp\\update.zip:\r\n\
            9f 86 d0 81 88 4c 7d 65 9a 2f ea a0 c5 5a d0 15 a3 bf 4f 1b 2b 0b 82 2c d1 5d 6c 15 b0 f0 0a 08\r\n\
            CertUtil: -hashfile command completed successfully.\r\n";
        let expected = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
        assert_eq!(certutil_sha256(spaced).as_deref(), Some(expected));
        assert_eq!(
            certutil_sha256(&format!("SHA256 hash of file x:\r\n{expected}\r\n")).as_deref(),
            Some(expected)
        );
        assert_eq!(certutil_sha256("no hash here"), None);
    }

    #[test]
    fn asset_names_cannot_escape_the_update_directory() {
        assert!(checked_asset_name("Tenca-linux-x86_64.tar.gz").is_ok());
        assert!(checked_asset_name("../tenca").is_err());
        assert!(checked_asset_name("/tmp/tenca").is_err());
        assert!(checked_asset_name("").is_err());
    }

    #[test]
    fn checksum_matches_the_named_asset() {
        let sums = "ABC  Tenca-linux-x86_64.tar.gz\nDEF  Tenca-linux-x86_64.AppImage\n";
        assert_eq!(
            expected_checksum(sums, "Tenca-linux-x86_64.tar.gz").unwrap(),
            "abc"
        );
        assert!(expected_checksum(sums, "missing").is_err());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_linux_tarball_swap_replaces_the_binary() {
        let root = std::env::temp_dir().join(format!("tenca-linux-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let payload = root.join("payload/Tenca-linux-x86_64");
        std::fs::create_dir_all(&payload).unwrap();
        std::fs::write(payload.join("tenca"), b"new").unwrap();
        let archive = root.join("update.tar.gz");
        assert!(
            Command::new("tar")
                .args(["-czf"])
                .arg(&archive)
                .arg("-C")
                .arg(root.join("payload"))
                .arg("Tenca-linux-x86_64")
                .status()
                .map(|status| status.success())
                .unwrap_or(false),
            "tar should build the test archive"
        );

        let target = root.join("target/tenca");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"old").unwrap();

        apply_binary_archive_to(&archive, &target, false).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));

        assert_eq!(std::fs::read(&target).expect("binary was replaced"), b"new");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_appimage_swap_replaces_the_file() {
        let root = std::env::temp_dir().join(format!("tenca-appimage-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("new.AppImage");
        std::fs::write(&source, b"new appimage").unwrap();
        let target = root.join("Tenca.AppImage");
        std::fs::write(&target, b"old appimage").unwrap();

        stage_and_replace(&source, &target, false).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));

        assert_eq!(
            std::fs::read(&target).expect("AppImage was replaced"),
            b"new appimage"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn the_windows_zip_swap_replaces_binaries() {
        let root = std::env::temp_dir().join(format!("tenca-win-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let package = root.join("package/Tenca");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("tenca.exe"), b"new tenca").unwrap();
        std::fs::write(package.join("uv.exe"), b"new uv").unwrap();
        let archive = root.join(WINDOWS_ZIP_ASSET);
        let status = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "Compress-Archive -LiteralPath $env:TENCA_ZIP_SRC -DestinationPath $env:TENCA_ZIP_DST -Force",
            ])
            .env("TENCA_ZIP_SRC", &package)
            .env("TENCA_ZIP_DST", &archive)
            .status()
            .expect("PowerShell should create the test zip");
        assert!(status.success());

        let target = root.join("Tenca's app");
        std::fs::create_dir_all(&target).unwrap();
        let exe = target.join("tenca.exe");
        std::fs::write(&exe, b"old tenca").unwrap();
        std::fs::write(target.join("uv.exe"), b"old uv").unwrap();
        std::fs::write(target.join("keep.txt"), b"user file").unwrap();

        let mut holding = Command::new("cmd")
            .args(["/C", "ping", "-n", "3", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("a helper process");
        let wait_pid = holding.id();

        apply_windows_archive_to(&archive, &target, &exe, wait_pid, false)
            .expect("the update helper should start");
        std::thread::sleep(std::time::Duration::from_millis(250));
        assert_eq!(
            std::fs::read(&exe).unwrap(),
            b"old tenca",
            "the update should wait for the running process to exit"
        );
        let _ = holding.wait();
        for _ in 0..200 {
            if std::fs::read(&exe).ok().as_deref() == Some(b"new tenca".as_slice()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(std::fs::read(&exe).unwrap(), b"new tenca");
        assert_eq!(std::fs::read(target.join("uv.exe")).unwrap(), b"new uv");
        assert_eq!(
            std::fs::read(target.join("keep.txt")).unwrap(),
            b"user file"
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(target_os = "windows")]
    #[ignore = "talks to GitHub"]
    fn the_published_windows_zip_downloads_and_matches_its_checksum() {
        let json = latest_json().expect("release json");
        let release = release_from(&json, WINDOWS_ZIP_ASSET)
            .expect("parse")
            .expect("a release");
        let archive = download(&release).expect("download");
        let head = std::fs::read(&archive).expect("read");
        assert!(head.starts_with(b"PK"));
        let _ = std::fs::remove_dir_all(archive.parent().unwrap());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_swap_replaces_the_bundle_in_place() {
        let root = std::env::temp_dir().join(format!("tenca-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let staged = root.join("new/Tenca.app");
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("marker"), b"new").unwrap();
        let archive = root.join("update.zip");
        assert!(
            Command::new("ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(&staged)
                .arg(&archive)
                .status()
                .map(|status| status.success())
                .unwrap_or(false),
            "ditto should build the test archive"
        );

        let target = root.join("target/Tenca.app");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("marker"), b"old").unwrap();

        apply_to(&archive, &target, false).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));

        let marker = std::fs::read(target.join("marker")).expect("bundle was replaced");
        assert_eq!(marker, b"new");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(target_os = "macos")]
    #[ignore = "talks to GitHub"]
    fn the_published_archive_downloads_and_matches_its_checksum() {
        let json = latest_json().expect("release json");
        let release = release_from(&json, MACOS_ASSET)
            .expect("parse")
            .expect("a release");
        let archive = download(&release).expect("download");
        let head = std::fs::read(&archive).expect("read");
        assert!(head.starts_with(b"PK"));
        let _ = std::fs::remove_dir_all(archive.parent().unwrap());
    }

    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "talks to GitHub"]
    fn the_published_linux_tarball_downloads_and_matches_its_checksum() {
        let json = latest_json().expect("release json");
        let release = release_from(&json, LINUX_TARBALL_ASSET)
            .expect("parse")
            .expect("a release");
        let archive = download(&release).expect("download");
        let head = std::fs::read(&archive).expect("read");
        assert!(head.starts_with(&[0x1f, 0x8b]));
        let _ = std::fs::remove_dir_all(archive.parent().unwrap());
    }
}
