use crate::app::prelude::*;
use crate::app::views::widgets::concentric;
use crate::app::*;

pub(crate) fn settings_section_header(
    icon: IconName,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .h_flex()
        .items_center()
        .gap_3()
        .w_full()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_center()
                .size(px(42.))
                .flex_shrink_0()
                .rounded_lg()
                .bg(cx.theme().muted)
                .child(Icon::new(icon).text_color(cx.theme().muted_foreground)),
        )
        .child(
            div()
                .v_flex()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    Label::new(title)
                        .text_xl()
                        .line_height(rems(1.75))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    Label::new(subtitle)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
}

pub(crate) fn settings_surface(cx: &mut Context<Tenca>) -> Div {
    div()
        .v_flex()
        .gap_4()
        .w_full()
        .rounded(concentric(8., 16.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .p_4()
}

pub(crate) fn settings_group_heading(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .v_flex()
        .gap_1()
        .w_full()
        .child(
            Label::new(title)
                .text_base()
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            Label::new(detail)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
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
        cx.theme().primary.opacity(0.09)
    } else {
        cx.theme().popover
    };
    let border = if selected {
        cx.theme().primary
    } else {
        cx.theme().border
    };
    let icon_background = if selected {
        cx.theme().primary.opacity(0.12)
    } else {
        cx.theme().muted
    };
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    Button::new(id)
        .ghost()
        .flex_1()
        .min_w_0()
        .h(px(100.))
        .p_3()
        .rounded(concentric(6., 12.))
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
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(30.))
                                        .flex_shrink_0()
                                        .rounded_md()
                                        .bg(icon_background)
                                        .child(Icon::new(icon).text_color(icon_color)),
                                )
                                .child(
                                    Label::new(title)
                                        .text_base()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(cx.theme().foreground),
                                ),
                        )
                        .children(
                            selected
                                .then(|| Icon::new(IconName::Check).text_color(cx.theme().primary)),
                        ),
                )
                .child(
                    Label::new(detail)
                        .text_sm()
                        .text_color(cx.theme().muted_foreground),
                ),
        )
}
