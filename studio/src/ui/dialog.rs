//! Common geometry for dialog actions. Callers keep their own focus handles,
//! keyboard contexts, click guards and localized labels.
use crate::style::{Theme, metrics};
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
    primary_with_hover(
        theme,
        button.hover(move |style| style.bg(rgb(theme.primary_hover()))),
    )
}

// Native picker controls already own their hover style.
pub(crate) fn primary_with_hover(theme: Theme, button: Stateful<Div>) -> Stateful<Div> {
    action(button)
        .bg(rgb(theme.ink))
        .text_color(rgb(theme.accent_on))
        .focus_visible(move |style| theme.primary_focus_ring(style))
}

#[cfg(all(test, debug_assertions))]
pub(crate) fn test_viewports() -> impl Iterator<Item = (crate::catalog::Locale, bool, f32, f32)> {
    use crate::catalog::Locale;
    [Locale::En, Locale::Vi].into_iter().flat_map(|locale| {
        [false, true].into_iter().flat_map(move |dark| {
            [(1440., 900.), (1024., 768.), (640., 430.)]
                .into_iter()
                .map(move |(w, h)| (locale, dark, w, h))
        })
    })
}
