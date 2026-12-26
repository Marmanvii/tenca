use crate::app::assets::TENCA_ICON_ASSET;
use crate::app::prelude::*;
use crate::app::*;
use gpui::Animation;

pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

pub(crate) fn concentric(inner: f32, padding: f32) -> Pixels {
    px(inner + padding)
}

pub(crate) fn count_label(text: impl Into<SharedString>, cx: &mut Context<Tenca>) -> Div {
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    div()
        .rounded_md()
        .px(px(4.))
        .mx(px(-4.))
        .child(
            Label::new(text)
                .text_xs()
                .font_family(mono)
                .text_color(muted),
        )
}

pub(crate) fn count_pulse(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    let primary = cx.theme().primary;
    count_label(text, cx).with_animation(
        id,
        Animation::new(Duration::from_millis(520)).with_easing(ease_out_cubic),
        move |el, delta| el.bg(primary.opacity(0.16 * (1.0 - delta))),
    )
}

pub(crate) fn brand_mark() -> Img {
    img(TENCA_ICON_ASSET)
        .size(px(40.))
        .flex_shrink_0()
}

pub(crate) fn card(cx: &mut Context<Tenca>) -> Div {
    div()
        .v_flex()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().popover)
}

pub(crate) fn divider(cx: &mut Context<Tenca>) -> Div {
    div().w_full().h(px(1.)).bg(cx.theme().border)
}

pub(crate) fn icon_tile(icon: IconName, cx: &mut Context<Tenca>) -> Div {
    div()
        .h_flex()
        .items_center()
        .justify_center()
        .w(px(32.))
        .h(px(32.))
        .flex_shrink_0()
        .rounded_md()
        .bg(cx.theme().muted)
        .child(Icon::new(icon).text_color(cx.theme().muted_foreground))
}

pub(crate) fn reveal_label() -> &'static str {
    if platform::MACOS {
        "Reveal in Finder"
    } else if platform::WINDOWS {
        "Show in File Explorer"
    } else {
        "Show in Folder"
    }
}

pub(crate) fn danger_ghost(cx: &mut Context<Tenca>) -> ButtonCustomVariant {
    let danger = cx.theme().danger;
    ButtonCustomVariant::new(cx)
        .foreground(danger)
        .hover_foreground(cx.theme().danger_active)
        .hover(danger.opacity(0.12))
        .active(danger.opacity(0.18))
}

pub(crate) fn ghost_button(id: impl Into<ElementId>) -> Button {
    Button::new(id).ghost().compact()
}

pub(crate) fn outline_button(id: impl Into<ElementId>) -> Button {
    Button::new(id).outline().compact()
}

pub(crate) fn primary_outline_button(
    id: impl Into<ElementId>,
    cx: &mut Context<Tenca>,
) -> Button {
    let primary = cx.theme().primary;
    let normal_text = cx.theme().primary_hover;
    let active_text = cx.theme().primary_active;
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(primary)
                .foreground(normal_text)
                .hover_foreground(active_text)
                .hover(primary.opacity(0.16))
                .active(primary.opacity(0.24)),
        )
        .bg(primary.opacity(0.10))
        .border_1()
        .border_color(primary)
        .active(|style| style.text_color(active_text))
        .compact()
}

pub(crate) fn toolbar(cx: &mut Context<Tenca>) -> Div {
    div()
        .h_flex()
        .items_center()
        .gap_2()
        .w_full()
        .rounded(concentric(6., 12.))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .px_3()
        .py_2()
}

pub(crate) fn column(width: f32) -> Div {
    div()
        .v_flex()
        .gap_5()
        .w_full()
        .max_w(px(width))
        .h_full()
        .min_h_0()
        .px(px(36.))
        .py(px(32.))
}

pub(crate) fn centered(inner: impl IntoElement) -> Div {
    div()
        .h_flex()
        .justify_center()
        .size_full()
        .min_h_0()
        .min_w_0()
        .child(inner)
}

pub(crate) fn page_icon(icon: IconName, cx: &mut Context<Tenca>) -> Div {
    div()
        .h_flex()
        .items_center()
        .justify_center()
        .size(px(42.))
        .flex_shrink_0()
        .rounded_lg()
        .bg(cx.theme().muted)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            Icon::new(icon)
                .size(px(20.))
                .text_color(cx.theme().muted_foreground),
        )
}

pub(crate) fn page_heading(
    icon: IconName,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: impl IntoElement,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .h_flex()
        .items_center()
        .justify_between()
        .gap_4()
        .w_full()
        .child(
            div()
                .h_flex()
                .items_start()
                .gap_3()
                .flex_1()
                .min_w_0()
                .child(page_icon(icon, cx))
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .flex_1()
                        .min_w_0()
                        .child(
                            Label::new(title)
                                .text_3xl()
                                .line_height(rems(2.5))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            Label::new(subtitle)
                                .text_sm()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
        )
        .child(div().flex_shrink_0().child(actions))
}

pub(crate) fn field_block(
    label: &str,
    help: Option<&str>,
    input: impl IntoElement,
    cx: &mut Context<Tenca>,
) -> Div {
    div()
        .v_flex()
        .gap(px(6.))
        .w_full()
        .child(
            Label::new(label.to_string())
                .text_sm()
                .font_weight(FontWeight::MEDIUM),
        )
        .child(input)
        .children(help.map(|text| {
            Label::new(text.to_string())
                .text_xs()
                .text_color(cx.theme().muted_foreground)
        }))
}

pub(crate) fn section_label(text: impl Into<SharedString>) -> Label {
    Label::new(text)
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
}

pub(crate) fn progress_bar(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    fraction: f32,
    loading: bool,
    cx: &mut Context<Tenca>,
) -> impl IntoElement {
    let value = if loading {
        0.0
    } else {
        fraction.clamp(0.0, 1.0) * 100.0
    };
    Progress::new(id)
        .value(value)
        .loading(loading)
        .color(cx.theme().primary)
        .accessibility_label(label)
        .h(px(6.))
}

pub(crate) fn meter_curve(level: f32) -> f32 {
    let level = level.clamp(0.0, 1.0);
    if level <= 0.0 {
        0.0
    } else {
        level.sqrt()
    }
}

pub(crate) fn meter_percent(level: f32) -> u32 {
    (meter_curve(level) * 100.0).round() as u32
}

pub(crate) fn meter_bar(
    id: &'static str,
    label: &'static str,
    level: f32,
    peak: f32,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let easing = cx.theme().motion_tokens().easing_move.clone();
    let animated = transition(
        id,
        meter_curve(level),
        Transition::new(Duration::from_millis(80)).easing(easing),
        window,
        cx,
    );
    let peak_curve = meter_curve(peak);
    let percent = meter_percent(level);
    let mut bar = div()
        .id(format!("{id}-track"))
        .relative()
        .w_full()
        .h(px(10.))
        .rounded_full()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .overflow_hidden()
        .role(gpui::Role::ProgressIndicator)
        .aria_label(format!("{label} level"))
        .aria_value(format!("{percent}%"))
        .child(
            div()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .bottom(px(0.))
                .w(relative(animated))
                .rounded_full()
                .bg(cx.theme().primary),
        );
    if peak_curve > animated + 0.02 {
        bar = bar.child(
            div()
                .absolute()
                .left(relative((peak_curve * 0.985).clamp(0.0, 0.985)))
                .top(px(0.))
                .bottom(px(0.))
                .w(px(2.))
                .bg(cx.theme().foreground.opacity(0.55)),
        );
    }
    bar
}

pub(crate) fn meter_column(
    id: &'static str,
    label: &'static str,
    level: f32,
    peak: f32,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let percent = meter_percent(level);
    let muted = cx.theme().muted_foreground;
    let mono = cx.theme().mono_font_family.clone();
    div()
        .v_flex()
        .gap_1()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(Label::new(label).text_xs().text_color(muted))
                .child(
                    Label::new(format!("{percent}%"))
                        .text_xs()
                        .font_family(mono)
                        .text_color(muted),
                ),
        )
        .child(meter_bar(id, label, level, peak, window, cx))
}
