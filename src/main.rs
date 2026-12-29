#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;

use app::assets::TencaAssets;
use app::Tenca;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use tenca::platform;

actions!(
    tenca,
    [
        NewMeeting,
        StopRecording,
        ShowMeetings,
        ShowLive,
        ShowSettings,
        ToggleSidebar,
        FocusSearch
    ]
);

fn main() {
    #[cfg(target_os = "linux")]
    tenca::platform::install_desktop_entry();
    tenca::legacy::migrate();
    let Some(_instance) = tenca::single::acquire() else {
        tenca::single::activate_existing();
        return;
    };
    gpui_kit::application()
        .with_assets(TencaAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            app::theme::init_fonts(cx);
            app::assets::init_icons(cx);
            app::theme::init(cx);
            #[cfg(target_os = "macos")]
            cx.bind_keys([
                KeyBinding::new("cmd-n", NewMeeting, None),
                KeyBinding::new("cmd-.", StopRecording, None),
                KeyBinding::new("cmd-1", ShowMeetings, None),
                KeyBinding::new("cmd-2", ShowLive, None),
                KeyBinding::new("cmd-,", ShowSettings, None),
                KeyBinding::new("cmd-b", ToggleSidebar, None),
                KeyBinding::new("cmd-k", FocusSearch, None),
            ]);
            #[cfg(not(target_os = "macos"))]
            cx.bind_keys([
                KeyBinding::new("ctrl-n", NewMeeting, None),
                KeyBinding::new("ctrl-.", StopRecording, None),
                KeyBinding::new("ctrl-1", ShowMeetings, None),
                KeyBinding::new("ctrl-2", ShowLive, None),
                KeyBinding::new("ctrl-,", ShowSettings, None),
                KeyBinding::new("ctrl-b", ToggleSidebar, None),
                KeyBinding::new("ctrl-k", FocusSearch, None),
            ]);
            let mut titlebar = TitleBar::title_bar_options();
            titlebar.title = Some("Tenca".into());
            #[cfg(target_os = "linux")]
            let icon = tenca::platform::window_icon();
            #[cfg(not(target_os = "linux"))]
            let icon = None;
            let options = WindowOptions {
                window_min_size: Some(size(px(820.), px(560.))),
                titlebar: Some(titlebar),
                app_id: Some("tenca".into()),
                icon,
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let view = cx.new(|cx| Tenca::new(window, cx));
                let observer = view.clone();
                let visibility =
                    window.observe_window_visibility(move |visibility, _window, cx| {
                        let mut hidden = !visibility.is_visible();
                        // macOS also reports a covered window as hidden; only a
                        // minimized window counts there.
                        if cfg!(target_os = "macos") {
                            hidden = hidden && platform::minimized();
                        }
                        observer.update(cx, |this, cx| this.visibility_changed(!hidden, cx));
                    });
                view.update(cx, |this, _| this._visibility = Some(visibility));
                let activation = view.update(cx, |this, cx| {
                    this.main_active = window.is_window_active();
                    cx.observe_window_activation(window, |this, window, cx| {
                        this.main_active = window.is_window_active();
                        this.sync_control_window(cx);
                    })
                });
                view.update(cx, |this, _| this._activation = Some(activation));
                if std::env::var("TENCA_AUTOSTART").is_ok() {
                    view.update(cx, |this, cx| this.autostart(cx));
                }
                view
            })
            .detach_and_log_err(cx);
        });
}
