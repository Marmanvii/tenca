use super::check::{checked_asset_name, expected_checksum, sha256_file};
use super::*;
use crate::tr;

/// Download the archive and check it against the release checksum list.
pub fn download(release: &Release) -> Result<PathBuf> {
    anyhow::ensure!(
        supported(),
        "{}",
        tr!("Automatic updates aren't available in this build.")
    );
    let asset_name = checked_asset_name(&release.asset_name)?;
    let dir = std::env::temp_dir().join(format!("tenca-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't prepare the update folder: {reason}.",
                reason = errors::io_problem(&err)
            )
        )
    })?;
    let archive = dir.join(asset_name);

    let archive_bytes = curl(&release.asset)?;
    std::fs::write(&archive, archive_bytes).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't save the update download: {reason}.",
                reason = errors::io_problem(&err)
            )
        )
    })?;
    let sums_bytes = curl(&release.sums)?;
    let sums = String::from_utf8(sums_bytes)
        .map_err(|_| anyhow!("{}", tr!("The release checksum file couldn't be read.")))?;
    let expected = expected_checksum(&sums, asset_name)?;
    let actual = sha256_file(&archive)?;
    anyhow::ensure!(
        actual == expected,
        "{}",
        tr!("The downloaded update failed verification and wasn't installed. Try again.")
    );
    Ok(archive)
}

pub(super) fn curl(url: &str) -> Result<Vec<u8>> {
    let out = crate::platform::hidden_command("curl")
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
        .context(tr!(
            "curl is required to check for updates. Install curl and try again."
        ))?;
    anyhow::ensure!(
        out.status.success(),
        "{}",
        tr!("Couldn't reach GitHub. Check your internet connection and try again.")
    );
    Ok(out.stdout)
}
