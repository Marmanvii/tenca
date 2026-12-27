use super::*;
use super::download::curl;
use crate::tr;

pub(super) fn target_asset() -> &'static str {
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
pub(super) fn appimage_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// `Some` only when the published tag is newer than the running build.
pub fn check() -> Result<Option<Release>> {
    anyhow::ensure!(
        supported(),
        "{}",
        tr!("Automatic updates aren't available in this build.")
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

pub(super) fn latest_json() -> Result<serde_json::Value> {
    let body = curl(&format!(
        "https://api.github.com/repos/{REPO}/releases/latest"
    ))?;
    serde_json::from_slice(&body)
        .map_err(|_| {
            anyhow!(
                "{}",
                tr!("GitHub's response couldn't be read. Try again in a moment.")
            )
        })
}

pub(super) fn checked_asset_name(name: &str) -> Result<&str> {
    anyhow::ensure!(
        !name.is_empty()
            && !name.contains('/')
            && !name.contains('\\')
            && name != "."
            && name != "..",
        "{}",
        tr!("The release has an invalid update file name.")
    );
    Ok(name)
}

pub(super) fn release_from(json: &serde_json::Value, asset_name: &str) -> Result<Option<Release>> {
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
                    "{}",
                    tr!(
                        "This release doesn't include {asset_name} yet. Try again once publishing finishes.",
                        asset_name = asset_name
                    )
                )
            })?,
        asset_name: asset_name.to_string(),
        sums: asset_url("sha256sums.txt").ok_or_else(|| {
            anyhow!(
                "{}",
                tr!("This release is missing its checksum file. Try again once publishing finishes.")
            )
        })?,
        page: json["html_url"].as_str().unwrap_or_default().to_string(),
        version,
    }))
}

pub(super) fn expected_checksum(sums: &str, asset_name: &str) -> Result<String> {
    sums.lines()
        .find_map(|line| {
            let (hash, name) = line.split_once("  ")?;
            (name.trim() == asset_name).then(|| hash.trim().to_ascii_lowercase())
        })
        .ok_or_else(|| {
            anyhow!(
                "{}",
                tr!(
                    "The release checksum file doesn't list {asset_name}. Try again once publishing finishes.",
                    asset_name = asset_name
                )
            )
        })
}

pub(super) fn sha256_file(path: &Path) -> Result<String> {
    #[cfg(target_os = "windows")]
    {
        let output = Command::new("certutil")
            .args(["-hashfile"])
            .arg(path)
            .arg("SHA256")
            .output()
            .context(tr!("certutil is required to verify updates. Install it and try again."))?;
        anyhow::ensure!(
            output.status.success(),
            "{}",
            tr!("certutil couldn't hash the update.")
        );
        let text = String::from_utf8_lossy(&output.stdout);
        return certutil_sha256(&text)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr!("certutil couldn't read the update's SHA-256 hash.")
                )
            });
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
            "{}",
            tr!("Couldn't verify the update because sha256sum or shasum isn't installed.")
        ))
    }
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn certutil_sha256(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let compact: String = line.chars().filter(|ch| !ch.is_whitespace()).collect();
        (compact.len() == 64 && compact.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| compact.to_ascii_lowercase())
    })
}
