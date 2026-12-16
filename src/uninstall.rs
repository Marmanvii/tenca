//! Removing the app and what it left on disk. The bundle is in use while the app
//! runs, so a detached shell removes paths after this process exits.

use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    crate::platform::home()
}

pub fn support_dir() -> PathBuf {
    crate::platform::support_dir()
}

pub fn documents_dir() -> PathBuf {
    crate::platform::documents_dir()
}

/// `/Applications/Tenca.app` when running from a bundle, `None` for a dev build.
pub fn bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let bundle = exe.ancestors().nth(3)?;
    if bundle.extension().is_some_and(|ext| ext == "app") {
        Some(bundle.to_path_buf())
    } else {
        None
    }
}

/// Homebrew keeps receipts for what it installed; deleting the bundle behind its
/// back leaves `brew list` pointing at something that no longer exists.
pub fn installed_by_brew() -> bool {
    ["/opt/homebrew/Caskroom/tenca", "/usr/local/Caskroom/tenca"]
        .iter()
        .any(|dir| Path::new(dir).is_dir())
}

pub fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    let Ok(read) = std::fs::read_dir(path) else {
        return 0;
    };
    read.flatten()
        .map(|entry| {
            let kind = entry.file_type().ok();
            if kind.is_some_and(|kind| kind.is_symlink()) {
                return 0;
            }
            dir_size(&entry.path())
        })
        .sum()
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The Inno Setup uninstaller beside an installed Windows copy.
#[cfg(target_os = "windows")]
pub fn installed_uninstaller() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let uninstaller = exe.parent()?.join("unins000.exe");
    uninstaller.is_file().then_some(uninstaller)
}

#[cfg(not(target_os = "windows"))]
pub fn installed_uninstaller() -> Option<PathBuf> {
    None
}

/// Files that belong to a portable Windows copy. Installed copies are removed by
/// their uninstaller instead.
#[cfg(target_os = "windows")]
pub fn app_files() -> Vec<PathBuf> {
    if installed_uninstaller().is_some() {
        return Vec::new();
    }
    let Ok(exe) = std::env::current_exe() else {
        return Vec::new();
    };
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let Some(dir) = exe.parent() else {
        return Vec::new();
    };
    let uv = dir.join("uv.exe");
    vec![exe, uv]
}

#[cfg(not(target_os = "windows"))]
pub fn app_files() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(not(target_os = "windows"))]
fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

#[cfg(any(target_os = "windows", test))]
fn quote_windows(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('"', ""))
}

#[cfg(any(target_os = "windows", test))]
fn windows_removal_script(paths: &[PathBuf], uninstaller: Option<&Path>) -> String {
    let mut script = String::from("ping -n 2 127.0.0.1 >nul");
    if let Some(uninstaller) = uninstaller {
        script.push_str(&format!(
            " & start \"\" /wait {} /VERYSILENT /SUPPRESSMSGBOXES /NORESTART",
            quote_windows(uninstaller)
        ));
    }
    for path in paths {
        let target = quote_windows(path);
        if path.is_dir() {
            script.push_str(&format!(" & rmdir /s /q {target}"));
        } else {
            script.push_str(&format!(" & del /f /q {target}"));
        }
    }
    script
}

pub fn spawn_removal(paths: &[PathBuf]) -> std::io::Result<()> {
    #[cfg(not(target_os = "windows"))]
    {
        let mut script = String::from("sleep 1; rm -rf --");
        for path in paths {
            script.push(' ');
            script.push_str(&quote(path));
        }
        std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(script)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let uninstaller = installed_uninstaller();
        let script = windows_removal_script(paths, uninstaller.as_deref());
        // cmd parses quotes itself; raw_arg keeps the script as one command line.
        std::process::Command::new("cmd")
            .raw_arg(format!("/C {script}"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_people_expect() {
        assert_eq!(human_size(999), "999 B");
        assert_eq!(human_size(1024), "1.0 KB");
        assert_eq!(human_size(4 * 1024 * 1024), "4.0 MB");
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn paths_with_spaces_and_quotes_are_quoted() {
        assert_eq!(quote(Path::new("/tmp/a b")), "'/tmp/a b'");
        assert_eq!(quote(Path::new("/tmp/it's")), "'/tmp/it'\\''s'");
    }

    #[test]
    fn windows_paths_are_double_quoted() {
        assert_eq!(
            quote_windows(Path::new(r"C:\a b\meeting")),
            "\"C:\\a b\\meeting\""
        );
    }

    #[test]
    fn windows_removal_runs_the_installer_uninstaller_first() {
        let paths = [PathBuf::from(r"C:\Users\A B\AppData\Roaming\Tenca")];
        let uninstaller = Path::new(r"C:\Users\A B\AppData\Local\Programs\Tenca\unins000.exe");
        let script = windows_removal_script(&paths, Some(uninstaller));
        let install = script
            .find("start \"\" /wait \"C:\\Users\\A B\\AppData\\Local\\Programs\\Tenca\\unins000.exe\" /VERYSILENT")
            .expect("uninstaller command");
        let settings = script
            .find(" /f /q \"C:\\Users\\A B\\AppData\\Roaming\\Tenca\"")
            .expect("settings removal");
        assert!(script.starts_with("ping -n 2"));
        assert!(install < settings);
    }

    #[test]
    fn windows_removal_script_deletes_known_files_without_an_uninstaller() {
        let paths = [PathBuf::from(r"C:\Tenca\tenca.exe")];
        let script = windows_removal_script(&paths, None);
        assert!(script.contains("del /f /q \"C:\\Tenca\\tenca.exe\""));
        assert!(!script.contains("unins000.exe"));
    }

    #[test]
    fn removal_deletes_paths_after_a_short_delay() {
        let dir = std::env::temp_dir().join(format!("tenca-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file"), b"x").unwrap();
        spawn_removal(&[dir.clone()]).unwrap();
        let wait = if cfg!(target_os = "windows") {
            3000
        } else {
            1600
        };
        std::thread::sleep(std::time::Duration::from_millis(wait));
        assert!(!dir.exists());
    }

    #[test]
    fn dir_size_sums_files() {
        let dir = std::env::temp_dir().join(format!("tenca-size-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("one"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.join("nested/two"), vec![0u8; 50]).unwrap();
        assert_eq!(dir_size(&dir), 150);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
