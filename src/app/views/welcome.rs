use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;

impl Tenca {
    pub(crate) fn welcome_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mic = system::microphone_permission();
        let audio = system::permission();
        let checking = self.checking;
        let intro = div()
            .h_flex()
            .items_start()
            .gap_3()
            .w_full()
            .child(page_icon(IconName::AudioWaveform, cx))
            .child(
                div()
                    .v_flex()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Label::new("Welcome to Tenca")
                            .text_3xl()
                            .line_height(rems(2.5))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        Label::new("Tenca records your microphone and the audio from the other apps, then writes one markdown file per meeting in Documents.")
                            .text_base()
                            .line_height(rems(1.5))
                            .text_color(cx.theme().muted_foreground),
                    ),
            );
        let permissions = card(cx)
            .p_5()
            .gap_0()
            .child(permission_row(
                "welcome-mic",
                "Microphone",
                "Your voice in the room.",
                mic,
                preflight::MIC_SETTINGS,
                cx,
            ))
            .child(divider(cx))
            .child(permission_row(
                "welcome-audio",
                "System audio",
                "The other people on a call or video.",
                audio,
                preflight::AUDIO_SETTINGS,
                cx,
            ));
        let actions = div()
            .h_flex()
            .items_center()
            .gap_3()
            .child(
                Button::new("check-permissions")
                    .loading(checking)
                    .disabled(checking)
                    .label(if checking {
                        "Checking…"
                    } else {
                        "Check permissions"
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.check_permissions(cx))),
            )
            .child(
                Button::new("continue-meetings")
                    .ghost()
                    .disabled(checking)
                    .label("Continue to meetings")
                    .on_click(cx.listener(|this, _, _, cx| this.finish_onboarding(cx))),
            );

        centered(
            column(620.)
                .child(intro)
                .child(permissions)
                .children(self.notice_view(cx))
                .child(actions)
                .child(
                    Label::new(if platform::MACOS {
                        "macOS asks the first time Tenca checks or starts a meeting."
                    } else if platform::WINDOWS {
                        "Windows grants microphone and system audio access without a prompt."
                    } else {
                        "Linux has no per-app audio permission; devices are checked when a meeting starts."
                    })
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
                ),
        )
    }
}

pub(crate) fn permission_row(
    id: &'static str,
    name: &'static str,
    detail: &'static str,
    state: Permission,
    url: Option<&'static str>,
    cx: &mut Context<Tenca>,
) -> Div {
    let (label, color) = match state {
        Permission::Authorized => ("Allowed", cx.theme().foreground),
        Permission::Denied => ("Off in System Settings", cx.theme().danger),
        Permission::Unknown => ("Not granted yet", cx.theme().muted_foreground),
    };
    div()
        .h_flex()
        .items_center()
        .gap_4()
        .w_full()
        .py(px(14.))
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(name)
                        .text_base()
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    Label::new(detail)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .child(Label::new(label).text_xs().text_color(color))
        .children(url.map(|url| {
            Button::new(id)
                .outline()
                .compact()
                .label("Open Settings")
                .on_click(move |_, _, _| {
                    platform::open(url);
                })
        }))
}
