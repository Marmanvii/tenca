//! Version check and self-update against GitHub releases. Requests go through
//! `curl`, available on macOS and Linux.

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const REPO: &str = "Marmanvii/tenca";
#[allow(dead_code)]
const MACOS_ASSET: &str = "Tenca-macos-arm64.zip";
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

/// Self-update supports macOS app bundles and Linux binaries or AppImages.
pub fn supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux"))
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
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
    anyhow::ensure!(
        supported(),
        "updates are only available in the macOS and Linux builds"
    );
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
    serde_json::from_slice(&body).context("release json")
}

fn checked_asset_name(name: &str) -> Result<&str> {
    anyhow::ensure!(
        !name.is_empty()
            && !name.contains('/')
            && !name.contains('\\')
            && name != "."
            && name != "..",
        "invalid release asset name"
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
            .ok_or_else(|| anyhow!("{asset_name} missing from the release"))?,
        asset_name: asset_name.to_string(),
        sums: asset_url("sha256sums.txt")
            .ok_or_else(|| anyhow!("sha256sums.txt missing"))?,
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
        .ok_or_else(|| anyhow!("no checksum for {asset_name}"))
}

fn sha256_file(path: &Path) -> Result<String> {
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
    Err(anyhow!("sha256sum or shasum is required to verify updates"))
}

/// Download the archive and check it against the release checksum list.
pub fn download(release: &Release) -> Result<PathBuf> {
    anyhow::ensure!(
        supported(),
        "updates are only available in the macOS and Linux builds"
    );
    let asset_name = checked_asset_name(&release.asset_name)?;
    let dir = std::env::temp_dir().join(format!("tenca-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let archive = dir.join(asset_name);

    std::fs::write(&archive, curl(&release.asset)?).context("download failed")?;
    let sums = String::from_utf8(curl(&release.sums)?).context("checksum list")?;
    let expected = expected_checksum(&sums, asset_name)?;
    let actual = sha256_file(&archive)?;
    anyhow::ensure!(actual == expected, "checksum mismatch, not installing");
    Ok(archive)
}

/// Replace the installed copy and reopen it once this process is gone.
pub fn apply(archive: &Path) -> Result<()> {
    anyhow::ensure!(
        supported(),
        "updates are only available in the macOS and Linux builds"
    );
    #[cfg(target_os = "macos")]
    {
        let bundle =
            crate::uninstall::bundle_path().ok_or_else(|| anyhow!("not running from a bundle"))?;
        apply_to(archive, &bundle, true)
    }
    #[cfg(target_os = "linux")]
    {
        apply_linux(archive)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = archive;
        Err(anyhow!(
            "updates are only available in the macOS and Linux builds"
        ))
    }
}

#[cfg(target_os = "macos")]
fn apply_to(archive: &Path, bundle: &Path, relaunch: bool) -> Result<()> {
    let parent = bundle
        .parent()
        .ok_or_else(|| anyhow!("bundle has no parent"))?;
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
        let exe =
            std::env::current_exe().context("could not locate the running Tenca binary")?;
        apply_binary_archive(archive, &exe)
    } else {
        Err(anyhow!("unexpected Linux update asset: {name}"))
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
    std::fs::create_dir_all(&work).context("could not create update directory")?;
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
            .context("tar is required to unpack Linux updates")?;
        anyhow::ensure!(status.success(), "could not unpack the update archive");
        let binary = find_update_binary(&work)
            .ok_or_else(|| anyhow!("Tenca binary missing from the update archive"))?;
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
        .ok_or_else(|| anyhow!("{} has no parent directory", target.display()))?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("tenca");
    let staged = parent.join(format!(".{name}.update-{}", std::process::id()));
    let _ = std::fs::remove_file(&staged);
    if let Err(err) = std::fs::copy(source, &staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(anyhow!(
            "could not replace {}: {err}. If Tenca is installed system-wide, update it with sudo or reinstall.",
            target.display()
        ));
    }
    if let Err(err) = set_executable(&staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(anyhow!("could not mark the update executable: {err}"));
    }
    let mut script = format!(
        "sleep 1; mv -f {} {}",
        quote(&staged),
        quote(&target)
    );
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
        .context("curl is required to check for updates")?;
    anyhow::ensure!(out.status.success(), "request failed: {url}");
    Ok(out.stdout)
}

fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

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
