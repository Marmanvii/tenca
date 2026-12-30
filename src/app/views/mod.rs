pub(crate) mod banners;
pub(crate) mod live;
pub(crate) mod live_chat;
pub(crate) mod meeting_view;
pub(crate) mod meetings;
pub(crate) mod progress;
pub(crate) mod rows;
pub(crate) mod settings;
pub(crate) mod sidebar;
pub(crate) mod welcome;
pub(crate) mod widgets;

pub(crate) use rows::*;
pub(crate) use settings::widgets::{
    settings_group_heading, settings_option, settings_section_header, settings_surface,
};
pub(crate) use widgets::*;

use crate::app::prelude::*;
use crate::app::*;
use crate::{
    FocusSearch, NewMeeting, ShowLive, ShowMeetings, ShowSettings, StopRecording, ToggleSidebar,
};

impl Render for Tenca {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let route = self.route.clone();
        let root = div()
            .id("root")
            .key_context("Tenca")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &NewMeeting, _, cx| {
                if !matches!(this.route, Route::Welcome) {
                    this.start(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &StopRecording, window, cx| {
                if this.finishing.is_some() {
                    this.cancel_finishing(cx);
                } else if this.handle.is_some() {
                    this.stop(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowMeetings, _, cx| {
                if !matches!(this.route, Route::Welcome) {
                    if this.finishing.is_some() {
                        this.live = true;
                        cx.notify();
                        return;
                    }
                    this.stop_playback();
                    this.route = Route::Meetings;
                    this.live = false;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, _, cx| {
                if !matches!(this.route, Route::Welcome) {
                    if this.finishing.is_some() {
                        this.live = true;
                        cx.notify();
                        return;
                    }
                    this.stop_playback();
                    this.route = Route::Settings;
                    this.live = false;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ShowLive, _, cx| {
                if this.handle.is_some() || this.checking || this.live {
                    this.live = true;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                if matches!(this.route, Route::Welcome) {
                    return;
                }
                if this.config.ui.sidebar_collapsed {
                    this.config.ui.sidebar_collapsed = false;
                    this.config.save();
                }
                let handle = this.query.read(cx).focus_handle(cx);
                window.focus(&handle, cx);
                cx.notify();
            }))
            .v_flex()
            .size_full()
            .child(TitleBar::new());

        if matches!(route, Route::Welcome) {
            let content = div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(self.welcome_view(cx));
            let overlay = self.toast_overlay(cx);
            return root.child(content.children(overlay)).into_any_element();
        }

        let sidebar_signature = self.sidebar_signature();
        self.sidebar_view.update(cx, |view, cx| {
            if view.sync(sidebar_signature) {
                cx.notify();
            }
        });
        let sidebar_width = if self.config.ui.sidebar_collapsed {
            64.
        } else {
            272.
        };
        let sidebar = self.sidebar_view.clone().cached(
            gpui::StyleRefinement::default()
                .w(px(sidebar_width))
                .h_full()
                .flex_shrink_0(),
        );
        let body = if self.finishing.is_some() {
            self.finishing_view(cx).into_any_element()
        } else if self.live && self.handle.is_some() {
            self.live_view(window, cx).into_any_element()
        } else if self.live {
            self.preparing_view(cx).into_any_element()
        } else {
            match route {
                Route::Welcome => unreachable!(),
                Route::Meetings => self.meetings_view(window, cx).into_any_element(),
                Route::Meeting(path) => self.meeting_view(&path, window, cx).into_any_element(),
                Route::Settings => self.settings_view(window, cx).into_any_element(),
            }
        };

        let content = div()
            .relative()
            .flex_1()
            .h_full()
            .min_h_0()
            .min_w_0()
            .child(body)
            .children(self.toast_overlay(cx));
        root.child(
            div()
                .h_flex()
                .flex_1()
                .min_h_0()
                .child(sidebar)
                .child(content),
        )
        .into_any_element()
    }
}
