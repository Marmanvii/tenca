#[cfg(any(target_os = "windows", test))]
use super::*;

#[cfg(target_os = "windows")]
pub(super) fn apply_windows(archive: &Path) -> Result<()> {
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
pub(super) fn apply_windows_archive_to(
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
        crate::platform::hidden_command("powershell.exe")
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
pub(super) fn stage_windows_payload(archive: &Path, work: &Path) -> Result<PathBuf> {
    let extract = work.join("extract");
    std::fs::create_dir_all(work).context("could not create update directory")?;
    let output = crate::platform::hidden_command("powershell.exe")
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
pub(super) fn find_windows_update_binary(root: &Path) -> Option<PathBuf> {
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
pub(super) fn quote_powershell(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "''"))
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn windows_update_script(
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
            try {{
                Add-Type -Namespace TencaShell -Name Native -MemberDefinition '[DllImport("shell32.dll")] public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);'
                [TencaShell.Native]::SHChangeNotify(0x08000000, 0x0000, [IntPtr]::Zero, [IntPtr]::Zero)
            }} catch {{}}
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
