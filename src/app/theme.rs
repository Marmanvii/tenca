use crate::app::prelude::*;
use crate::app::Tenca;
use std::borrow::Cow;

const TENCA_THEME: &str = include_str!("../../assets/tenca-theme.json");
const TENCA_DARK_THEME: &str = include_str!("../../assets/tenca-theme-dark.json");

pub(crate) fn init_fonts(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(&include_bytes!("../../assets/fonts/Satoshi-Regular.ttf")[..]),
            Cow::Borrowed(&include_bytes!("../../assets/fonts/Satoshi-Medium.ttf")[..]),
            Cow::Borrowed(&include_bytes!("../../assets/fonts/Satoshi-Bold.ttf")[..]),
            Cow::Borrowed(&include_bytes!("../../assets/fonts/GeistMono-Regular.ttf")[..]),
        ])
        .expect("bundled Tenca fonts must load");
}

pub(crate) fn init(cx: &mut App) {
    let light: ThemeConfig =
        serde_json::from_str(TENCA_THEME).expect("assets/tenca-theme.json is valid");
    let dark: ThemeConfig =
        serde_json::from_str(TENCA_DARK_THEME).expect("assets/tenca-theme-dark.json is valid");
    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(light);
        theme.dark_theme = Rc::new(dark);
    });
}

/// Apply the saved appearance: force light or dark (including the native
/// window chrome), or clear the override and follow the system.
pub(crate) fn apply(appearance: AppearanceMode, window: Option<&mut Window>, cx: &mut App) {
    let (mode, forced) = match appearance {
        AppearanceMode::Light => (ThemeMode::Light, Some(WindowAppearance::Light)),
        AppearanceMode::Dark => (ThemeMode::Dark, Some(WindowAppearance::Dark)),
        AppearanceMode::System => {
            cx.set_window_appearance(None);
            (system_mode(window.as_deref(), cx), None)
        }
    };
    if let Some(forced) = forced {
        cx.set_window_appearance(Some(forced));
    }
    Theme::change(mode, window, cx);
}

fn system_mode(window: Option<&Window>, cx: &App) -> ThemeMode {
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        cx.window_appearance().into()
    }
    #[cfg(not(target_os = "macos"))]
    {
        window
            .map(|window| window.appearance())
            .unwrap_or_else(|| cx.window_appearance())
            .into()
    }
}

impl Tenca {
    pub(crate) fn set_appearance(
        &mut self,
        appearance: AppearanceMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.config.ui.appearance == appearance {
            return;
        }
        self.config.ui.appearance = appearance;
        self.config.save();
        apply(appearance, Some(window), cx);
        cx.notify();
    }

    pub(crate) fn cycle_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = match self.config.ui.appearance {
            AppearanceMode::System => AppearanceMode::Dark,
            AppearanceMode::Dark => AppearanceMode::Light,
            AppearanceMode::Light => AppearanceMode::System,
        };
        self.set_appearance(next, window, cx);
    }
}
