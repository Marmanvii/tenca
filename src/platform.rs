//! Paths and shell integration that differ between macOS and Linux.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const MACOS: bool = cfg!(target_os = "macos");
pub const WINDOWS: bool = cfg!(target_os = "windows");

pub fn home() -> PathBuf {
    #[cfg(target_os = "windows")]
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default();
    #[cfg(not(target_os = "windows"))]
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home)
}

/// Where the app keeps its config, lock and log.
#[cfg(target_os = "macos")]
pub fn support_dir() -> PathBuf {
    home().join("Library/Application Support/Tenca")
}

#[cfg(target_os = "linux")]
pub fn support_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("tenca"),
        _ => home().join(".config/tenca"),
    }
}

#[cfg(target_os = "windows")]
pub fn support_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("Tenca"),
        _ => home().join("AppData/Roaming/Tenca"),
    }
}

/// Brings minimized windows back (macOS). Other platforms restore through
/// their window manager when the window is activated.
#[cfg(target_os = "macos")]
pub fn restore_minimized() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let windows: *mut AnyObject = msg_send![app, windows];
        if windows.is_null() {
            return;
        }
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let window: *mut AnyObject = msg_send![windows, objectAtIndex: index];
            if window.is_null() {
                continue;
            }
            let minimized: bool = msg_send![window, isMiniaturized];
            if minimized {
                let _: () = msg_send![window, deminiaturize: std::ptr::null_mut::<AnyObject>()];
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn restore_minimized() {}

/// Whether any of the app's windows is minimized. macOS reports a fully
/// covered window as hidden too, so the control window keys off this instead.
#[cfg(target_os = "macos")]
pub fn minimized() -> bool {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return false;
        }
        let windows: *mut AnyObject = msg_send![app, windows];
        if windows.is_null() {
            return false;
        }
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let window: *mut AnyObject = msg_send![windows, objectAtIndex: index];
            if window.is_null() {
                continue;
            }
            let iconified: bool = msg_send![window, isMiniaturized];
            if iconified {
                return true;
            }
        }
        false
    }
}

#[cfg(not(target_os = "macos"))]
pub fn minimized() -> bool {
    false
}

pub fn documents_dir() -> PathBuf {
    home().join("Documents/Tenca")
}

/// Build a command that does not flash a console window on Windows.
pub(crate) fn hidden_command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Opens a file, folder or URL with the desktop's default handler.
pub fn open(path: impl AsRef<std::ffi::OsStr>) {
    let target = path.as_ref();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(target).spawn();
    #[cfg(target_os = "windows")]
    let _ = hidden_command("cmd")
        .args(["/C", "start", ""])
        .arg(target)
        .spawn();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let _ = Command::new("xdg-open").arg(target).spawn();
}

/// Shows a file in the file manager.
pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        if path.is_dir() {
            let _ = Command::new("explorer").arg(path).spawn();
        } else {
            let _ = Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        open(folder);
    }
}

/// Best-effort desktop notification for update availability.
pub fn notify(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        #[allow(deprecated)]
        {
            use objc2_foundation::{NSString, NSUserNotification, NSUserNotificationCenter};
            let notification = NSUserNotification::new();
            notification.setTitle(Some(&NSString::from_str(title)));
            notification.setInformativeText(Some(&NSString::from_str(body)));
            NSUserNotificationCenter::defaultUserNotificationCenter()
                .deliverNotification(&notification);
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("notify-send")
            .args(["-a", "Tenca", title, body])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let title = title.replace('\'', "''").replace(['\r', '\n'], " ");
        let body = body.replace('\'', "''").replace(['\r', '\n'], " ");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms;              Add-Type -AssemblyName System.Drawing;              $notify = New-Object System.Windows.Forms.NotifyIcon;              $notify.Icon = [System.Drawing.SystemIcons]::Information;              $notify.BalloonTipTitle = '{title}';              $notify.BalloonTipText = '{body}';              $notify.Visible = $true;              $notify.ShowBalloonTip(10000);              Start-Sleep -Seconds 11;              $notify.Dispose();"
        );
        let _ = hidden_command("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &script,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = (title, body);
    }
}

/// Copies text to the system clipboard.
#[cfg(target_os = "linux")]
const DESKTOP_ICONS: &[(u32, &[u8])] = &[
    (16, include_bytes!("../assets/icons/tenca-16.png")),
    (24, include_bytes!("../assets/icons/tenca-24.png")),
    (32, include_bytes!("../assets/icons/tenca-32.png")),
    (48, include_bytes!("../assets/icons/tenca-48.png")),
    (64, include_bytes!("../assets/icons/tenca-64.png")),
    (128, include_bytes!("../assets/icons/tenca-128.png")),
    (256, include_bytes!("../assets/icons/tenca-256.png")),
    (512, include_bytes!("../assets/icons/tenca-512.png")),
];

#[cfg(target_os = "linux")]
const WINDOW_ICON: &[u8] = include_bytes!("../assets/icons/tenca-256.png");

/// The X11 window icon. Wayland windows take their icon from the desktop file.
#[cfg(target_os = "linux")]
pub fn window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    let icon = image::load_from_memory(WINDOW_ICON).ok()?.to_rgba8();
    Some(std::sync::Arc::new(icon))
}

#[cfg(target_os = "linux")]
fn data_home() -> PathBuf {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home().join(".local/share"),
    }
}

#[cfg(target_os = "linux")]
fn write_if_changed(path: &Path, bytes: &[u8]) -> bool {
    if std::fs::read(path).is_ok_and(|existing| existing == bytes) {
        return false;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, bytes).is_ok()
}

#[cfg(target_os = "linux")]
fn desktop_exec_target() -> PathBuf {
    // Inside an AppImage current_exe is a temporary mount path; point the menu
    // entry at the AppImage file itself instead.
    std::env::var_os("APPIMAGE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from("tenca"))
}

#[cfg(target_os = "linux")]
fn desktop_exec(path: &Path) -> String {
    let mut escaped = String::from("\"");
    for ch in path.to_string_lossy().chars() {
        match ch {
            '"' | '`' | '$' | '\\' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            '%' => escaped.push_str("%%"),
            _ => escaped.push(ch),
        }
    }
    escaped.push('"');
    escaped
}

#[cfg(target_os = "linux")]
fn desktop_entry(exec: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName=Tenca\nGenericName=Meeting Transcription\nComment=Local-first meeting transcription\nExec={}\nIcon={}\nTerminal=false\nCategories=AudioVideo;Audio;\nKeywords=transcription;meeting;speech;audio;\nStartupNotify=true\nStartupWMClass=tenca\n",
        desktop_exec(exec),
        icon.display()
    )
}

/// Installs the application menu entry and icon theme files for this binary.
///
/// The window sets app_id `tenca`, so Wayland compositors match the toplevel
/// to `tenca.desktop` for its title-bar, taskbar and launcher icon.
#[cfg(target_os = "linux")]
pub fn install_desktop_entry() {
    let data = data_home();
    let mut icons_changed = false;
    let icons = data.join("icons/hicolor");
    for (size, bytes) in DESKTOP_ICONS {
        let path = icons.join(format!("{size}x{size}")).join("apps/tenca.png");
        icons_changed |= write_if_changed(&path, bytes);
    }

    let exec = desktop_exec_target();
    let icon = icons.join("512x512").join("apps/tenca.png");
    let applications = data.join("applications");
    let desktop_changed = write_if_changed(
        &applications.join("tenca.desktop"),
        desktop_entry(&exec, &icon).as_bytes(),
    );

    let quiet = |program: &str, args: &[&std::ffi::OsStr]| {
        let _ = Command::new(program)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    };
    if desktop_changed {
        quiet("update-desktop-database", &[applications.as_os_str()]);
    }
    if icons_changed && icons.join("index.theme").exists() {
        quiet(
            "gtk-update-icon-cache",
            &[
                std::ffi::OsStr::new("-f"),
                std::ffi::OsStr::new("-t"),
                icons.as_os_str(),
            ],
        );
    }
    if desktop_changed || icons_changed {
        quiet("kbuildsycoca6", &[std::ffi::OsStr::new("--noincremental")]);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod desktop_tests {
    use super::*;

    #[test]
    fn desktop_entry_names_the_app_and_binary() {
        let icon = Path::new("/home/u/.local/share/icons/hicolor/512x512/apps/tenca.png");
        let entry = desktop_entry(Path::new("/opt/Tenca/tenca"), icon);
        assert!(entry.contains("Name=Tenca\n"));
        assert!(entry.contains("Exec=\"/opt/Tenca/tenca\"\n"));
        assert!(entry.contains(&format!("Icon={}\n", icon.display())));
        assert!(entry.contains("StartupWMClass=tenca\n"));
    }

    #[test]
    fn desktop_exec_quotes_reserved_characters() {
        assert_eq!(
            desktop_exec(Path::new("/opt/Tenca/tenca")),
            "\"/opt/Tenca/tenca\""
        );
        assert_eq!(
            desktop_exec(Path::new("/opt/100% \"x\"/tenca")),
            "\"/opt/100%% \\\"x\\\"/tenca\""
        );
    }
}

pub fn copy(text: &str) -> bool {
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip", &[])];
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];

    for (program, args) in candidates {
        let mut command = hidden_command(program);
        command
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // pbcopy transcodes stdin using the process locale; force UTF-8 so
        // accented text is not written as MacRoman mojibake.
        #[cfg(target_os = "macos")]
        command.env("LC_CTYPE", "UTF-8");
        let Ok(mut child) = command.spawn() else {
            continue;
        };
        let wrote = match child.stdin.take() {
            Some(mut stdin) => stdin.write_all(text.as_bytes()).is_ok(),
            None => false,
        };
        // wl-copy and xclip fork a server; waiting keeps the pipe open until
        // the text is handed over.
        let status = child.wait();
        if wrote && matches!(status, Ok(status) if status.success()) {
            return true;
        }
    }
    false
}
