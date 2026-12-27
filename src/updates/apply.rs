use super::*;
#[cfg(target_os = "linux")]
use super::check::appimage_path;
use crate::tr;
#[cfg(target_os = "windows")]
use super::windows::apply_windows;

/// Replace the installed copy and reopen it once this process is gone.
pub fn apply(archive: &Path) -> Result<()> {
    anyhow::ensure!(
        supported(),
        "{}",
        tr!("Automatic updates aren't available in this build.")
    );
    #[cfg(target_os = "macos")]
    {
        let bundle =
            crate::uninstall::bundle_path().ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr!("Tenca isn't running from an app bundle, so it can't update itself.")
                )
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
        Err(anyhow!(
            "{}",
            tr!("Automatic updates aren't available in this build.")
        ))
    }
}

#[cfg(target_os = "macos")]
pub(super) fn apply_to(archive: &Path, bundle: &Path, relaunch: bool) -> Result<()> {
    let parent = bundle
        .parent()
        .ok_or_else(|| anyhow!("{}", tr!("Tenca couldn't locate its app bundle folder.")))?;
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
pub(super) fn apply_linux(archive: &Path) -> Result<()> {
    let name = archive
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if name == LINUX_APPIMAGE_ASSET {
        let appimage = appimage_path().ok_or_else(|| {
            anyhow!(
                "{}",
                tr!("cannot replace the AppImage because APPIMAGE is not set")
            )
        })?;
        stage_and_replace(archive, &appimage, true)
    } else if name == LINUX_TARBALL_ASSET {
        let exe = std::env::current_exe().context("could not locate the running Tenca binary")?;
        apply_binary_archive(archive, &exe)
    } else {
        Err(anyhow!(
            "{}",
            tr!(
                "The update file doesn't match this Linux installation: {name}.",
                name = name
            )
        ))
    }
}

#[cfg(target_os = "linux")]
pub(super) fn apply_binary_archive(archive: &Path, exe: &Path) -> Result<()> {
    apply_binary_archive_to(archive, exe, true)
}

#[cfg(target_os = "linux")]
pub(super) fn apply_binary_archive_to(archive: &Path, exe: &Path, relaunch: bool) -> Result<()> {
    let work = std::env::temp_dir().join(format!("tenca-update-{}-unpack", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|err| {
        anyhow!(
            "{}",
            tr!(
                "Couldn't prepare the update folder: {reason}.",
                reason = errors::io_problem(&err)
            )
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
            .context(tr!("tar is required to unpack Linux updates. Install tar and try again."))?;
        anyhow::ensure!(
            status.success(),
            "{}",
            tr!("The update archive couldn't be unpacked.")
        );
        let binary = find_update_binary(&work)
            .ok_or_else(|| {
                anyhow!(
                    "{}",
                    tr!("The update archive doesn't contain the Tenca binary.")
                )
            })?;
        stage_and_replace(&binary, exe, relaunch)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

#[cfg(target_os = "linux")]
pub(super) fn find_update_binary(root: &Path) -> Option<PathBuf> {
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
pub(super) fn stage_and_replace(source: &Path, target: &Path, relaunch: bool) -> Result<()> {
    let target = std::fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    let parent = target
        .parent()
        .ok_or_else(|| {
            anyhow!(
                "{}",
                tr!(
                    "Tenca couldn't locate the folder for its binary at {path}.",
                    path = target.display()
                )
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
            "{}",
            tr!(
                "Couldn't replace {path}: {error}. If Tenca is installed system-wide, update it with sudo or reinstall.",
                path = target.display(),
                error = err
            )
        ));
    }
    if let Err(err) = set_executable(&staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(anyhow!(
            "{}",
            tr!("Couldn't mark the update executable: {error}.", error = err)
        ));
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
pub(super) fn set_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions)
}

#[cfg(not(target_os = "windows"))]
pub(super) fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(not(target_os = "windows"))]
pub(super) fn spawn(script: &str) -> Result<()> {
    Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}
