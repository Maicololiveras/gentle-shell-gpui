//! Dot overrides decorate its own chrome, never the shared session or app theme.
use super::avatar::style::{Bubble, Chat, Motion, Style};
use super::{Surfaces, avatar};
use crate::shared::{language::text, ui};
use gpui_kit::component::h_flex;
use gpui_kit::*;

pub(super) fn active(cx: &App) -> Option<&avatar::Appearance> {
    cx.try_global::<Surfaces>()
        .filter(|s| !s.private)
        .and_then(|s| s.avatar.as_ref())
}

pub(super) fn rounded(style: Option<Style>) -> bool {
    style.is_some_and(|s| s.bubble == Bubble::Rounded)
}

pub(super) fn bubble(base: Div, style: Option<Style>) -> Div {
    if rounded(style) {
        base.rounded_lg()
    } else {
        base.rounded_full()
    }
}

pub(super) fn chrome(base: Div, style: Style) -> Div {
    let base = base
        .bg(rgb(style.palette.background.0))
        .text_color(rgb(style.palette.foreground.0));
    match style.chat {
        Chat::Compact => base.p_1().gap_1(),
        Chat::Comfortable => base.p_2().gap_2(),
    }
}

pub(super) fn entrance(element: Div, style: Option<Style>, cx: &App) -> AnyElement {
    if style.is_some_and(|s| s.motion == Motion::Subtle) && !cx.reduce_motion() {
        ui::appear("dot-entrance", element).into_any_element()
    } else {
        element.into_any_element()
    }
}

pub(crate) fn welcome(cx: &App) -> Div {
    let appearance = active(cx);
    let style = appearance.and_then(|a| a.style);
    let image = appearance.map_or_else(avatar::rose, |a| a.image.clone());
    gpui_kit::component::v_flex()
        .debug_selector(|| "dot-welcome".into())
        .items_center()
        .gap_3()
        .child(
            bubble(div(), style)
                .size(rems(6.))
                .overflow_hidden()
                .child(img(image).size_full()),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(rems(1.5))
                .text_color(ui::fg())
                .child(text(cx, "dot.title")),
        )
}

pub(super) fn heading(appearance: Option<&avatar::Appearance>, cx: &App) -> Div {
    let style = appearance.and_then(|a| a.style);
    let image = appearance.map_or_else(avatar::rose, |a| a.image.clone());
    let mut badge = bubble(div(), style)
        .flex_none()
        .size(rems(32. / 16.))
        .overflow_hidden()
        .child(img(image).size_full());
    if let Some(style) = style {
        badge = badge.border_1().border_color(rgb(style.palette.accent.0));
    }
    h_flex()
        .min_w_0()
        .gap_2()
        .text_sm()
        .child(badge)
        .child(div().min_w_0().truncate().child(text(cx, "dot.title")))
}
