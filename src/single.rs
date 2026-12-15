//! One running copy of the app. A second launch focuses the first window.

use std::fs::{File, OpenOptions};
use std::path::Path;

pub struct Instance {
    _file: File,
}

pub fn acquire() -> Option<Instance> {
    let dir = crate::uninstall::support_dir();
    let _ = std::fs::create_dir_all(&dir);
    lock_at(&dir.join("app.lock"))
}

pub fn lock_at(path: &Path) -> Option<Instance> {
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(path)
        .ok()?;
    match file.try_lock() {
        Ok(()) => Some(Instance { _file: file }),
        Err(_) => None,
    }
}

pub fn activate_existing() {
    #[cfg(target_os = "macos")]
    if let Some(bundle) = crate::uninstall::bundle_path() {
        let _ = std::process::Command::new("open").arg(bundle).spawn();
    }
    #[cfg(target_os = "windows")]
    unsafe {
        #[link(name = "user32")]
        extern "system" {
            fn FindWindowW(class: *const u16, title: *const u16) -> isize;
            fn ShowWindow(window: isize, command: i32) -> i32;
            fn SetForegroundWindow(window: isize) -> i32;
        }
        let title: Vec<u16> = "Tenca".encode_utf16().chain(std::iter::once(0)).collect();
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        if window != 0 {
            ShowWindow(window, 9);
            SetForegroundWindow(window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_lock_waits_until_the_first_drops() {
        let path = std::env::temp_dir().join(format!("tenca-lock-{}", std::process::id()));
        let first = lock_at(&path).expect("first lock");
        assert!(lock_at(&path).is_none());
        drop(first);
        assert!(lock_at(&path).is_some());
        let _ = std::fs::remove_file(&path);
    }
}
