use crate::app::prelude::*;
use crate::app::*;
use crate::app::views::*;
use tenca::tr;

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
                        Label::new(tr!("Welcome to Tenca"))
                            .text_3xl()
                            .line_height(rems(2.5))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        Label::new(tr!("Records your microphone and other apps' audio. Saves each meeting as a Markdown file in Documents."))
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
                tr!("Microphone"),
                tr!("Your voice in the room."),
                mic,
                preflight::MIC_SETTINGS,
                cx,
            ))
            .child(divider(cx))
            .child(permission_row(
                "welcome-audio",
                tr!("System audio"),
                tr!("The other people on a call or video."),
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
                    .primary()
                    .loading(checking)
                    .disabled(checking)
                    .label(tr!("Check permissions"))
                    .on_click(cx.listener(|this, _, _, cx| this.check_permissions(cx))),
            )
            .child(
                Button::new("continue-meetings")
                    .ghost()
                    .disabled(checking)
                    .label(tr!("Go to meetings"))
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
                        tr!("macOS asks the first time Tenca checks or starts a meeting.")
                    } else if platform::WINDOWS {
                        tr!("Windows grants microphone and system audio access without a prompt.")
                    } else {
                        tr!("Linux has no per-app audio permission; devices are checked when a meeting starts.")
                    })
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
                ),
        )
    }
}

pub(crate) fn permission_row(
    id: &'static str,
    name: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    state: Permission,
    url: Option<&'static str>,
    cx: &mut Context<Tenca>,
) -> Div {
    let (label, color) = match state {
        Permission::Authorized => (tr!("Allowed"), cx.theme().success),
        Permission::Denied => (tr!("Off in System Settings"), cx.theme().danger),
        Permission::Unknown => (tr!("Not granted yet"), cx.theme().muted_foreground),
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
            outline_button(id)
                .label(tr!("Open Settings"))
                .on_click(move |_, _, _| {
                    platform::open(url);
                })
        }))
}
