use super::*;
use crate::tr;

/// The shared STT Bridge virtualenv may not exist until the local engine has
/// been started once. Model downloads need only huggingface_hub and tqdm, so
/// create the venv and install those packages here; the engine setup later
/// adds the rest of its dependencies to the same venv.
pub(super) fn ensure_download_python(dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).context(tr!("Couldn't create the STT Bridge data folder."))?;
    let python = stt_bridge::supervisor::venv_python();
    let venv = dir.join("venv");
    if venv.exists() && !interpreter_works(&python) {
        std::fs::remove_dir_all(&venv)
            .context(tr!("Couldn't replace the local engine environment."))?;
    }
    if python.exists() && download_deps_ready(&python) {
        return Ok(python);
    }

    let uv = find_executable("uv", &["/opt/homebrew/bin/uv", "/usr/local/bin/uv"]);
    if !python.exists() {
        let mut uv_error = None;
        if let Some(uv) = &uv {
            match uv_python(uv) {
                Some(base) => {
                    let mut command = Command::new(&base);
                    command.args(["-m", "venv", "--clear"]).arg(&venv);
                    match run_setup_command(command, "python -m venv") {
                        Ok(()) => {}
                        Err(err) => uv_error = Some(err),
                    }
                }
                None => uv_error = Some(anyhow!("{}", tr!("Couldn't find Python 3.11 with uv."))),
            }
        }
        if !python.exists() {
            if let Some((python3, prefix)) = python_launcher() {
                let mut command = Command::new(&python3);
                command.args(&prefix).args(["-m", "venv", "--clear"]).arg(&venv);
                run_setup_command(command, "python -m venv")
                    .context(tr!("Couldn't create the local engine environment."))?;
            } else {
                return match uv_error {
                    Some(err) => {
                        Err(err.context(tr!("Couldn't create the local engine environment.")))
                    }
                    None => Err(anyhow!(
                        "{}",
                        tr!("Install uv or Python 3 to set up the local engine environment.")
                    )),
                };
            }
        }
    }
    if !python.exists() {
        return Err(anyhow!(
            "{}",
            tr!(
                "The local engine environment has no Python at {path}.",
                path = python.display()
            )
        ));
    }
    if !download_deps_ready(&python) {
        let installed = match &uv {
            Some(uv) => {
                let mut command = Command::new(uv);
                command
                    .args(["pip", "install", "--quiet", "--python"])
                    .arg(&python)
                    .args(["huggingface_hub", "tqdm"]);
                run_setup_command(command, "uv pip install").is_ok()
            }
            None => false,
        };
        if !installed {
            let mut command = Command::new(&python);
            command
                .args(["-m", "pip", "install", "--quiet", "huggingface_hub", "tqdm"]);
            run_setup_command(command, "pip install")
                .context(tr!("Couldn't install the model downloader packages."))?;
        }
    }
    if !download_deps_ready(&python) {
        return Err(anyhow!(
            "{}",
            tr!("The local engine environment is missing huggingface_hub or tqdm.")
        ));
    }
    Ok(python)
}

/// Programs shipped beside the app: `uv.exe` in the Windows zip, `uv` in the
/// Linux tarball and AppImage.
pub(super) fn bundled_program(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let file = if cfg!(target_os = "windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    for folder in [dir.to_path_buf(), dir.join("tools"), dir.join("bin")] {
        let candidate = folder.join(&file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub(super) fn runs(program: &Path, prefix: &[&str]) -> bool {
    Command::new(program)
        .args(prefix)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// A Python 3 launcher and its leading arguments. Windows often has `py` or
/// `python` rather than `python3`.
pub(super) fn python_launcher() -> Option<(PathBuf, Vec<&'static str>)> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "windows") {
        &[("python3", &[]), ("python", &[]), ("py", &["-3"])]
    } else {
        &[("python3", &[]), ("python", &[])]
    };
    for (name, prefix) in candidates {
        if runs(Path::new(name), prefix) {
            return Some((PathBuf::from(name), prefix.to_vec()));
        }
    }
    for extra in ["/usr/bin/python3", "/opt/homebrew/bin/python3", "/usr/local/bin/python3"] {
        if Path::new(extra).is_file() {
            return Some((PathBuf::from(extra), Vec::new()));
        }
    }
    None
}

pub(super) fn find_executable(name: &str, extra: &[&str]) -> Option<PathBuf> {
    if let Some(found) = bundled_program(name) {
        return Some(found);
    }
    let found = Command::new(name)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);
    if found {
        return Some(PathBuf::from(name));
    }
    extra.iter().map(PathBuf::from).find(|path| path.is_file())
}

/// Whether a virtualenv interpreter actually starts.
pub(super) fn interpreter_works(python: &Path) -> bool {
    Command::new(python)
        .args(["-c", "import sys"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// Asks uv for a CPython 3.11 path, preferring the junction-resolved path.
pub(super) fn query_uv_python(uv: &Path) -> Option<PathBuf> {
    for resolve in [true, false] {
        let mut command = Command::new(uv);
        command.args(["python", "find"]);
        if resolve {
            command.arg("--resolve-links");
        }
        command.arg("3.11");
        command.stdin(Stdio::null()).stderr(Stdio::null());
        let Ok(output) = command.output() else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(line) = text.lines().rev().find(|line| !line.trim().is_empty()) {
            let path = PathBuf::from(line.trim());
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

/// Uses uv to obtain CPython 3.11, then lets CPython create the venv.
/// `uv venv` writes a Windows trampoline that can fail to follow uv's
/// managed-Python junction and then cannot launch at all.
pub(super) fn uv_python(uv: &Path) -> Option<PathBuf> {
    if let Some(path) = query_uv_python(uv) {
        return Some(path);
    }
    let mut command = Command::new(uv);
    command.args(["python", "install", "3.11"]);
    let _ = run_setup_command(command, "uv python install");
    query_uv_python(uv)
}

pub(super) fn download_deps_ready(python: &Path) -> bool {
    Command::new(python)
        .args(["-c", "import huggingface_hub, tqdm"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub(super) fn run_setup_command(mut command: Command, what: &str) -> Result<()> {
    command.stdin(Stdio::null());
    let output = command
        .output()
        .with_context(|| tr!("Couldn't start {what}.", what = what))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail: String = stderr
            .trim()
            .lines()
            .last()
            .unwrap_or("")
            .chars()
            .take(300)
            .collect();
        return Err(anyhow!(
            "{}",
            tr!(
                "Local engine setup failed while running {what}: {detail}",
                what = what,
                detail = detail
            )
        ));
    }
    Ok(())
}

pub(super) fn run_row_download(
    engine: &Engine,
    python: &Path,
    script: &Path,
    model: &str,
    progress_path: &Path,
) -> Result<()> {
    let _ = std::fs::remove_file(progress_path);
    let mut child = Command::new(python)
        .arg(script)
        .arg(model)
        .arg(progress_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context(tr!("Tenca couldn't start the model downloader."))?;
    loop {
        if let Ok(text) = std::fs::read_to_string(progress_path) {
            if let Ok(download) =
                serde_json::from_str::<stt_bridge::supervisor::DownloadProgress>(&text)
            {
                if let Ok(mut shared) = engine.inner.lock() {
                    shared.downloads.insert(
                        model.to_string(),
                        DownloadState {
                            downloaded: download.downloaded,
                            total: download.total,
                            file: download.file,
                        },
                    );
                }
            }
        }
        match child.try_wait()? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => {
                eprintln!("download: {model} exited with {status}");
                return Err(anyhow!(
                    "{}",
                    tr!("The download stopped before finishing. Check your internet connection and try again.")
                ));
            }
            None => std::thread::sleep(Duration::from_millis(150)),
        }
    }
}
