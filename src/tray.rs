//! Native menu-bar and system-tray recording control.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use crate::tr;
use anyhow::{anyhow, Context, Result};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

const OPEN_ID: &str = "tenca.open";
const TOGGLE_ID: &str = "tenca.toggle";
const QUIT_ID: &str = "tenca.quit";

#[cfg(target_os = "macos")]
const IDLE_ICON: &[u8] = include_bytes!("../assets/tray/macos-idle.png");
#[cfg(target_os = "macos")]
const RECORDING_ICON: &[u8] = include_bytes!("../assets/tray/macos-recording.png");
#[cfg(not(target_os = "macos"))]
const IDLE_ICON: &[u8] = include_bytes!("../assets/icons/tenca-32.png");
#[cfg(not(target_os = "macos"))]
const RECORDING_ICON: &[u8] = include_bytes!("../assets/tray/color-recording.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    Toggle,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayStatus {
    Idle,
    Starting,
    Recording { elapsed: u64 },
    Finishing,
}

impl TrayStatus {
    pub fn toggle_label(self) -> String {
        match self {
            Self::Idle => tr!("Start meeting"),
            Self::Starting => tr!("Starting meeting…"),
            Self::Recording { elapsed } => {
                tr!("Stop recording ({time})", time = clock(elapsed))
            }
            Self::Finishing => tr!("Finishing transcription…"),
        }
    }

    pub fn toggle_enabled(self) -> bool {
        matches!(self, Self::Idle | Self::Recording { .. })
    }

    pub fn is_recording(self) -> bool {
        matches!(self, Self::Recording { .. })
    }

    pub fn tooltip(self) -> String {
        match self {
            Self::Idle => "Tenca".to_string(),
            Self::Starting => tr!("Tenca: starting meeting"),
            Self::Recording { elapsed } => {
                tr!("Tenca: recording {time}", time = clock(elapsed))
            }
            Self::Finishing => tr!("Tenca: finishing transcription"),
        }
    }
}

fn clock(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn action_for_id(id: &str) -> Option<TrayAction> {
    match id {
        OPEN_ID => Some(TrayAction::Open),
        TOGGLE_ID => Some(TrayAction::Toggle),
        QUIT_ID => Some(TrayAction::Quit),
        _ => None,
    }
}

fn decode_icon(bytes: &[u8]) -> Result<Icon> {
    let image = image::load_from_memory(bytes).context("decoding tray icon")?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    #[cfg(target_os = "macos")]
    let scale = 2.0;
    #[cfg(not(target_os = "macos"))]
    let scale = 1.0;
    Icon::from_rgba_with_scale(rgba.into_raw(), width, height, scale)
        .map_err(|err| anyhow!("{err}"))
}

fn idle_icon() -> Result<Icon> {
    decode_icon(IDLE_ICON)
}

fn recording_icon() -> Result<Icon> {
    decode_icon(RECORDING_ICON)
}

pub struct Tray {
    icon: TrayIcon,
    open: MenuItem,
    toggle: MenuItem,
    quit: MenuItem,
    status: TrayStatus,
    _menu: Menu,
}

impl Tray {
    pub fn new() -> Result<(Self, Receiver<TrayAction>)> {
        let (tx, rx) = mpsc::channel();
        install_menu_handler(tx.clone());
        install_click_handler(tx);

        let open = MenuItem::builder()
            .id(MenuId::new(OPEN_ID))
            .text(tr!("Open Tenca"))
            .build();
        let toggle = MenuItem::builder()
            .id(MenuId::new(TOGGLE_ID))
            .text(TrayStatus::Idle.toggle_label())
            .enabled(TrayStatus::Idle.toggle_enabled())
            .build();
        let quit = MenuItem::builder()
            .id(MenuId::new(QUIT_ID))
            .text(tr!("Quit Tenca"))
            .build();

        let menu = Menu::new();
        menu.append(&open).context("building tray menu")?;
        menu.append(&tray_icon::menu::PredefinedMenuItem::separator())
            .context("building tray menu")?;
        menu.append(&toggle).context("building tray menu")?;
        menu.append(&tray_icon::menu::PredefinedMenuItem::separator())
            .context("building tray menu")?;
        menu.append(&quit).context("building tray menu")?;

        let icon = idle_icon().context("loading tray icon")?;
        let builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip(TrayStatus::Idle.tooltip())
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .with_menu_on_right_click(cfg!(target_os = "windows"));
        #[cfg(target_os = "macos")]
        let builder = builder
            .with_autosave_name("dev.marmanvii.tenca.tray")
            .with_icon_templated(icon);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(icon);
        let icon = builder.build().map_err(|err| anyhow!("{err}"))?;
        #[cfg(target_os = "linux")]
        icon.set_title(Some("Tenca"));

        Ok((
            Self {
                icon,
                open,
                toggle,
                quit,
                status: TrayStatus::Idle,
                _menu: menu,
            },
            rx,
        ))
    }

    pub fn refresh_labels(&mut self) {
        self.open.set_text(tr!("Open Tenca"));
        self.quit.set_text(tr!("Quit Tenca"));
        self.toggle.set_text(self.status.toggle_label());
        if let Err(err) = self.icon.set_tooltip(Some(self.status.tooltip())) {
            eprintln!("tray tooltip: {err}");
        }
    }

    pub fn set_status(&mut self, status: TrayStatus) {
        if self.status == status {
            return;
        }
        let icon_changed = self.status.is_recording() != status.is_recording();
        self.status = status;
        self.toggle.set_text(status.toggle_label());
        self.toggle.set_enabled(status.toggle_enabled());
        if let Err(err) = self.icon.set_tooltip(Some(status.tooltip())) {
            eprintln!("tray tooltip: {err}");
        }
        if icon_changed {
            self.set_icon(status.is_recording());
        }
    }

    fn set_icon(&self, recording: bool) {
        let icon = match if recording {
            recording_icon()
        } else {
            idle_icon()
        } {
            Ok(icon) => icon,
            Err(err) => {
                eprintln!("tray icon: {err:#}");
                return;
            }
        };
        #[cfg(target_os = "macos")]
        let result = if recording {
            self.icon.set_icon(Some(icon))
        } else {
            self.icon.set_icon_templated(Some(icon))
        };
        #[cfg(not(target_os = "macos"))]
        let result = self.icon.set_icon(Some(icon));
        if let Err(err) = result {
            eprintln!("tray icon: {err}");
        }
    }
}

fn install_menu_handler(tx: Sender<TrayAction>) {
    let previous = MenuEvent::set_event_handler(None);
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if let Some(action) = action_for_id(event.id().as_ref()) {
            let _ = tx.send(action);
        } else if let Some(previous) = &previous {
            previous(event);
        }
    })));
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn install_click_handler(tx: Sender<TrayAction>) {
    tray_icon::TrayIconEvent::set_event_handler(Some(move |event| {
        if let tray_icon::TrayIconEvent::Click {
            button: tray_icon::MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        } = event
        {
            let _ = tx.send(TrayAction::Open);
        }
    }));
}

#[cfg(target_os = "macos")]
fn install_click_handler(_tx: Sender<TrayAction>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_labels_follow_mode() {
        let idle = TrayStatus::Idle;
        assert_eq!(idle.toggle_label(), "Start meeting");
        assert!(idle.toggle_enabled());
        assert_eq!(idle.tooltip(), "Tenca");

        let starting = TrayStatus::Starting;
        assert_eq!(starting.toggle_label(), "Starting meeting…");
        assert!(!starting.toggle_enabled());
        assert_eq!(starting.tooltip(), "Tenca: starting meeting");

        let recording = TrayStatus::Recording { elapsed: 65 };
        assert_eq!(recording.toggle_label(), "Stop recording (01:05)");
        assert!(recording.toggle_enabled());
        assert!(recording.is_recording());
        assert_eq!(recording.tooltip(), "Tenca: recording 01:05");

        let finishing = TrayStatus::Finishing;
        assert_eq!(finishing.toggle_label(), "Finishing transcription…");
        assert!(!finishing.toggle_enabled());
        assert_eq!(finishing.tooltip(), "Tenca: finishing transcription");
    }

    #[test]
    fn menu_ids_map_to_actions() {
        assert_eq!(action_for_id(OPEN_ID), Some(TrayAction::Open));
        assert_eq!(action_for_id(TOGGLE_ID), Some(TrayAction::Toggle));
        assert_eq!(action_for_id(QUIT_ID), Some(TrayAction::Quit));
        assert_eq!(action_for_id("tenca.unknown"), None);
    }

    #[test]
    fn tray_icons_decode() {
        for bytes in [IDLE_ICON, RECORDING_ICON] {
            let image = image::load_from_memory(bytes)
                .expect("tray icon is a valid PNG")
                .to_rgba8();
            assert!(image.width() >= 32);
            assert_eq!(image.width(), image.height());
            assert!(image.pixels().any(|pixel| pixel[3] > 0));
        }
    }
}
