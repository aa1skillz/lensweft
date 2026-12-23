//! Common geometry for dialog actions. Callers keep their own focus handles,
//! keyboard contexts, click guards and localized labels.
use crate::style::{PRIMARY, PRIMARY_HOVER, PRIMARY_TEXT, Theme, metrics};
use gpui::{Div, Stateful, div, prelude::*, px, rgb};

pub(crate) fn footer() -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .justify_end()
        .gap_2()
}

fn action(button: Stateful<Div>) -> Stateful<Div> {
    button
        .h(px(metrics::BUTTON))
        .min_w(px(84.))
        .px_2()
        .justify_center()
}

pub(crate) fn secondary(theme: Theme, button: Stateful<Div>) -> Stateful<Div> {
    action(button)
        .border_1()
        .border_color(rgb(theme.control_outline))
}

pub(crate) fn primary(theme: Theme, button: Stateful<Div>) -> Stateful<Div> {
    primary_with_hover(theme, button.hover(|style| style.bg(rgb(PRIMARY_HOVER))))
}

// Native picker controls already own their hover style.
pub(crate) fn primary_with_hover(theme: Theme, button: Stateful<Div>) -> Stateful<Div> {
    action(button)
        .bg(rgb(PRIMARY))
        .text_color(rgb(PRIMARY_TEXT))
        .focus_visible(move |style| theme.primary_focus_ring(style))
}
