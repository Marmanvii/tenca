use crate::app::prelude::*;

pub(crate) const TENCA_ICON_ASSET: &str = "tenca/icon.png";
pub(crate) const PHOSPHOR_PREFIX: &str = "tenca/icons/phosphor/";
pub(crate) const PROVIDER_OPENROUTER_ASSET: &str = "tenca/providers/openrouter.svg";
pub(crate) const PROVIDER_OLLAMA_ASSET: &str = "tenca/providers/ollama.svg";

macro_rules! phosphor_assets {
    ($($name:literal),* $(,)?) => {
        fn phosphor_asset(name: &str) -> Option<&'static [u8]> {
            Some(match name {
                $($name => &include_bytes!(concat!("../../assets/icons/phosphor/", $name))[..],)*
                _ => return None,
            })
        }

        const PHOSPHOR_FILES: &[&str] = &[$(concat!("tenca/icons/phosphor/", $name)),*];
    };
}

phosphor_assets!(
    "arrow-counter-clockwise.svg",
    "arrow-down.svg",
    "arrow-right.svg",
    "arrows-out-simple.svg",
    "bell.svg",
    "caret-down.svg",
    "caret-left.svg",
    "caret-right.svg",
    "caret-up.svg",
    "check-circle.svg",
    "check.svg",
    "circle-notch.svg",
    "clock.svg",
    "cloud.svg",
    "copy.svg",
    "dots-six-vertical.svg",
    "download-simple.svg",
    "file-arrow-down.svg",
    "file-text.svg",
    "folder-open.svg",
    "folder.svg",
    "funnel.svg",
    "gear.svg",
    "globe.svg",
    "info.svg",
    "laptop.svg",
    "magnifying-glass.svg",
    "microphone.svg",
    "monitor.svg",
    "moon.svg",
    "note-pencil.svg",
    "notebook.svg",
    "package.svg",
    "paper-plane-tilt.svg",
    "pause.svg",
    "pencil-simple.svg",
    "play.svg",
    "plus.svg",
    "sidebar-simple.svg",
    "sparkle.svg",
    "square.svg",
    "sun.svg",
    "trash.svg",
    "tray.svg",
    "warning-circle.svg",
    "waveform.svg",
    "x.svg",
);

fn phosphor_path(stem: &str) -> Option<&'static str> {
    Some(match stem {
        "x" => "tenca/icons/phosphor/x.svg",
        "trash" => "tenca/icons/phosphor/trash.svg",
        "check" => "tenca/icons/phosphor/check.svg",
        "mic" => "tenca/icons/phosphor/microphone.svg",
        "circle-alert" => "tenca/icons/phosphor/warning-circle.svg",
        "loader-circle" => "tenca/icons/phosphor/circle-notch.svg",
        "file-text" => "tenca/icons/phosphor/file-text.svg",
        "sparkles" => "tenca/icons/phosphor/sparkle.svg",
        "rotate-ccw" => "tenca/icons/phosphor/arrow-counter-clockwise.svg",
        "info" => "tenca/icons/phosphor/info.svg",
        "copy" => "tenca/icons/phosphor/copy.svg",
        "audio-lines" | "audio-waveform" => "tenca/icons/phosphor/waveform.svg",
        "settings" => "tenca/icons/phosphor/gear.svg",
        "search" => "tenca/icons/phosphor/magnifying-glass.svg",
        "plus" => "tenca/icons/phosphor/plus.svg",
        "pencil" => "tenca/icons/phosphor/pencil-simple.svg",
        "folder-open" => "tenca/icons/phosphor/folder-open.svg",
        "square-pen" => "tenca/icons/phosphor/note-pencil.svg",
        "square" => "tenca/icons/phosphor/square.svg",
        "play" => "tenca/icons/phosphor/play.svg",
        "inbox" => "tenca/icons/phosphor/tray.svg",
        "file-down" => "tenca/icons/phosphor/file-arrow-down.svg",
        "chevron-up" => "tenca/icons/phosphor/caret-up.svg",
        "chevron-down" => "tenca/icons/phosphor/caret-down.svg",
        "chevron-right" => "tenca/icons/phosphor/caret-right.svg",
        "chevron-left" => "tenca/icons/phosphor/caret-left.svg",
        "bell" => "tenca/icons/phosphor/bell.svg",
        "sun" => "tenca/icons/phosphor/sun.svg",
        "send" => "tenca/icons/phosphor/paper-plane-tilt.svg",
        "pause" => "tenca/icons/phosphor/pause.svg",
        "panel-left-open" | "panel-left-close" => "tenca/icons/phosphor/sidebar-simple.svg",
        "package" => "tenca/icons/phosphor/package.svg",
        "notebook-pen" => "tenca/icons/phosphor/notebook.svg",
        "moon" => "tenca/icons/phosphor/moon.svg",
        "monitor" => "tenca/icons/phosphor/monitor.svg",
        "maximize-2" => "tenca/icons/phosphor/arrows-out-simple.svg",
        "list-filter" => "tenca/icons/phosphor/funnel.svg",
        "laptop" => "tenca/icons/phosphor/laptop.svg",
        "grip-vertical" => "tenca/icons/phosphor/dots-six-vertical.svg",
        "globe" => "tenca/icons/phosphor/globe.svg",
        "folder-closed" => "tenca/icons/phosphor/folder.svg",
        "file-clock" => "tenca/icons/phosphor/clock.svg",
        "download" => "tenca/icons/phosphor/download-simple.svg",
        "cloud" => "tenca/icons/phosphor/cloud.svg",
        "circle-check" => "tenca/icons/phosphor/check-circle.svg",
        "arrow-right" => "tenca/icons/phosphor/arrow-right.svg",
        "arrow-down" => "tenca/icons/phosphor/arrow-down.svg",
        _ => return None,
    })
}

pub(crate) fn init_icons(cx: &mut App) {
    gpui_kit::component::set_icon_resolver(cx, |path, _| {
        let stem = path.rsplit('/').next()?.strip_suffix(".svg")?;
        Some(SharedString::from(phosphor_path(stem)?))
    });
}

pub(crate) struct TencaAssets;

impl AssetSource for TencaAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == TENCA_ICON_ASSET {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/icons/tenca-128.png"
            ))));
        }
        if let Some(name) = path.strip_prefix(PHOSPHOR_PREFIX) {
            return Ok(phosphor_asset(name).map(Cow::Borrowed));
        }
        if path == PROVIDER_OPENROUTER_ASSET {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/providers/openrouter.svg"
            ))));
        }
        if path == PROVIDER_OLLAMA_ASSET {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/providers/ollama.svg"
            ))));
        }
        gpui_kit::assets::AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut assets = gpui_kit::assets::AllAssets.list(path)?;
        if TENCA_ICON_ASSET.starts_with(path) {
            assets.push(SharedString::from(TENCA_ICON_ASSET));
        }
        if PHOSPHOR_PREFIX.starts_with(path) {
            assets.extend(
                PHOSPHOR_FILES
                    .iter()
                    .map(|asset| SharedString::from(*asset)),
            );
        }
        for asset in [PROVIDER_OPENROUTER_ASSET, PROVIDER_OLLAMA_ASSET] {
            if asset.starts_with(path) {
                assets.push(SharedString::from(asset));
            }
        }
        Ok(assets)
    }
}
