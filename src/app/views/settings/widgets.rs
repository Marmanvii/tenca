use crate::app::prelude::*;
use crate::app::*;

pub(crate) fn settings_section_header(
    icon: IconName,
    title: impl Into<SharedString>,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .h_flex()
        .items_center()
        .gap(px(10.))
        .w_full()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_center()
                .size(px(36.))
                .flex_shrink_0()
                .rounded(px(10.))
                .bg(cx.theme().muted)
                .child(
                    Icon::new(icon)
                        .size(px(18.))
                        .text_color(cx.theme().muted_foreground),
                ),
        )
        .child(
            Label::new(title)
                .text_lg()
                .line_height(rems(1.5))
                .font_weight(FontWeight::SEMIBOLD),
        )
}

pub(crate) fn settings_surface(cx: &mut Context<Tenca>) -> Div {
    div()
        .v_flex()
        .gap(px(10.))
        .w_full()
        .rounded(px(12.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
        .p_3()
}

pub(crate) fn settings_group_heading(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &mut Context<Tenca>,
) -> Div {
    let detail = detail.into();
    div()
        .v_flex()
        .gap_1()
        .w_full()
        .child(
            Label::new(title)
                .text_base()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children((!detail.is_empty()).then(|| {
            Label::new(detail)
                .text_xs()
                .text_color(cx.theme().muted_foreground)
        }))
}

pub(crate) fn settings_option(
    id: &'static str,
    icon: IconName,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    selected: bool,
    disabled: bool,
    cx: &mut Context<Tenca>,
    on_click: impl Fn(&mut Tenca, &mut Window, &mut Context<Tenca>) + 'static,
) -> impl IntoElement {
    let background = if selected {
        cx.theme().accent
    } else {
        cx.theme().muted
    };
    let border = if selected {
        cx.theme().primary
    } else {
        cx.theme().border.opacity(0.7)
    };
    let icon_color = if selected {
        cx.theme().accent_foreground
    } else {
        cx.theme().muted_foreground
    };
    let title_color = if selected {
        cx.theme().accent_foreground
    } else {
        cx.theme().foreground
    };
    Button::new(id)
        .ghost()
        .flex_1()
        .min_w_0()
        .h(px(100.))
        .p_3()
        .rounded(px(12.))
        .border_1()
        .border_color(border)
        .bg(background)
        .selected(selected)
        .toggled(selected)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }))
        .child(
            div()
                .v_flex()
                .gap_2()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .w_full()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    div().flex_shrink_0().child(
                                        Icon::new(icon)
                                            .size(px(20.))
                                            .text_color(icon_color),
                                    ),
                                )
                                .child(
                                    Label::new(title)
                                        .text_base()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(title_color),
                                ),
                        )
                        .children(
                            selected
                                .then(|| Icon::new(IconName::Check).text_color(cx.theme().accent_foreground)),
                        ),
                )
                .child(
                    Label::new(detail)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
}
